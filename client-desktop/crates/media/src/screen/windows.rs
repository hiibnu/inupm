//! What a thread of Windows needs while WebRTC looks at a screen on it.

use std::ptr;

use windows::{
    Graphics::Capture::GraphicsCaptureSession,
    Win32::{
        Foundation::HWND,
        Graphics::Gdi::{
            DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW,
            EnumDisplayDevicesW,
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            SystemInformation::{GetVersionExW, OSVERSIONINFOW},
        },
        UI::WindowsAndMessaging::{
            DispatchMessageW, IsWindow, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW,
        },
    },
    core::PCWSTR,
};

/// COM on this thread. Has to outlive every capturer on it.
pub(super) struct Com {
    is_own: bool,
}

impl Com {
    pub fn new() -> Self {
        // SAFETY: Every start that worked is ended once, on the same thread.
        #[expect(unsafe_code, reason = "starts COM")]
        let started = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        // An error means that the thread has COM of another kind, which does too.
        Self {
            is_own: started.is_ok(),
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.is_own {
            // SAFETY: See `new`.
            #[expect(unsafe_code, reason = "ends COM")]
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Hands out the messages of this thread. Windows tells WebRTC in one of them that
/// a window was closed.
pub(super) fn hear() {
    let mut message = MSG::default();
    // SAFETY: The message is filled before it is handed out.
    #[expect(unsafe_code, reason = "reads messages")]
    unsafe {
        while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&raw const message);
        }
    }
}

/// Whether the window that WebRTC lists under `id` is still there. One that its
/// application only hides would be shared again as soon as it is shown. A minimised
/// one is not hidden.
pub(super) fn is_open(id: u64) -> bool {
    let window = usize::try_from(id).map(|it| HWND(ptr::without_provenance_mut(it)));
    // SAFETY: Takes any number, also one that was never a window.
    #[expect(unsafe_code, reason = "asks the system")]
    window.is_ok_and(|it| unsafe { IsWindow(Some(it)).as_bool() && IsWindowVisible(it).as_bool() })
}

/// The screens of this computer when sharing began. Without Windows.Graphics.Capture
/// WebRTC knows the shared one only by its place, where another one is after one was
/// plugged in or out. Its own list still has the old ones then.
///
/// shortcut: a change in the moment between `has_changed` and the picture is missed,
/// which sends one picture of the other screen.
pub(super) struct Screens(Vec<(u32, u32)>);

impl Screens {
    /// Goes before the capturer, which makes its own list.
    pub fn new() -> Self {
        Self(screens())
    }

    /// Whether the place of a screen may belong to another one now.
    pub fn has_changed(&self) -> bool {
        let now = screens();
        // None at all is an answer that did not come.
        !now.is_empty() && now != self.0
    }
}

/// The number of each screen that is on, and whether it is the first one: the graphics
/// card of that comes first in the list of WebRTC.
fn screens() -> Vec<(u32, u32)> {
    let size = u32::try_from(size_of::<DISPLAY_DEVICEW>()).unwrap_or(0);
    let screen = |at| {
        let mut screen = DISPLAY_DEVICEW {
            cb: size,
            ..Default::default()
        };
        // SAFETY: There is room for the answer, and it says how much.
        #[expect(unsafe_code, reason = "asks the system")]
        let is_there = unsafe { EnumDisplayDevicesW(PCWSTR::null(), at, &raw mut screen, 0) };
        is_there.as_bool().then_some((at, screen.StateFlags.0))
    };
    let is_on = |it: &(u32, u32)| it.1 & DISPLAY_DEVICE_ACTIVE.0 != 0;
    let all = (0..).map_while(screen).filter(is_on);
    all.map(|(at, flags)| (at, flags & DISPLAY_DEVICE_PRIMARY_DEVICE.0))
        .collect()
}

/// Whether WebRTC shares screens with Windows.Graphics.Capture, which stays on the one
/// that was chosen. The same questions as in its `IsWgcSupported`, also with the version
/// that Windows gives to an application without a manifest.
pub(super) fn stays_on_screen() -> bool {
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: u32::try_from(size_of::<OSVERSIONINFOW>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: There is room for the answer, and it says how much.
    #[expect(unsafe_code, reason = "asks the system")]
    let is_known = unsafe { GetVersionExW(&raw mut version) }.is_ok();
    is_known
        && version.dwMajorVersion == 10
        && version.dwBuildNumber >= 19041
        && GraphicsCaptureSession::IsSupported().unwrap_or(false)
}
