//! What WebRTC does not tell about the sound of Windows: which device is the usual
//! one, and which one has changed under what plays or records on it.

use std::{
    collections::HashMap,
    mem::forget,
    sync::{Mutex, OnceLock, PoisonError},
};

use windows::Win32::{
    Media::Audio::{
        EDataFlow, IMMDeviceEnumerator, IMMNotificationClient, MMDeviceEnumerator, eCapture,
        eCommunications, eRender,
    },
    System::Com::{CLSCTX_ALL, CoCreateInstance, CoIncrementMTAUsage, CoTaskMemFree},
};

use ear::Ear;

/// How often each device changed, by its ID.
static CHANGES: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);

/// Whether COM works on every thread that did not start it in its own way. It stays
/// so until the application ends, as starting it anew for every look would cost more.
pub(crate) fn has_com() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| {
        // SAFETY: Takes nothing, and may be called from any thread.
        #[expect(unsafe_code, reason = "starts COM")]
        unsafe {
            CoIncrementMTAUsage().is_ok()
        }
    })
}

/// The ID that WebRTC gives the usual microphone.
pub(super) fn microphone() -> Option<String> {
    usual(eCapture)
}

/// The ID that WebRTC gives the usual speaker.
pub(super) fn speaker() -> Option<String> {
    usual(eRender)
}

/// That for talking, as WebRTC takes it too. An error means that there is none.
fn usual(flow: EDataFlow) -> Option<String> {
    if !has_com() {
        return None;
    }
    // SAFETY: COM is there, and the text is copied before it is given back.
    #[expect(unsafe_code, reason = "asks the system")]
    unsafe {
        let all: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = all.GetDefaultAudioEndpoint(flow, eCommunications).ok()?;
        let text = device.GetId().ok()?;
        let id = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        id
    }
}

/// How often the device came back or got another format since this was first asked.
/// WebRTC then stops on it without a word, although its ID is the same as before.
///
/// shortcut: other changes that stop it, such as spatial sound, are not noticed until
/// another device is chosen.
pub(super) fn changes(id: &str) -> u32 {
    static HEARS: OnceLock<()> = OnceLock::new();
    HEARS.get_or_init(listen);
    let changes = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
    let count = changes.as_ref().and_then(|it| it.get(id));
    count.copied().unwrap_or(0)
}

/// Listens until the application ends.
fn listen() {
    if !has_com() {
        return;
    }
    // SAFETY: COM is there, and both are kept for ever, as they have to be while
    // Windows calls them.
    #[expect(unsafe_code, reason = "asks the system")]
    unsafe {
        let all = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL);
        let Ok::<IMMDeviceEnumerator, _>(all) = all else {
            return;
        };
        let ear = IMMNotificationClient::from(Ear);
        if all.RegisterEndpointNotificationCallback(&ear).is_ok() {
            forget((all, ear));
        }
    }
}

#[expect(
    unsafe_code,
    clippy::inline_always,
    clippy::ref_as_ptr,
    reason = "what `implement` writes"
)]
mod ear {
    use std::sync::PoisonError;

    use windows::{
        Win32::{
            Foundation::PROPERTYKEY,
            Media::Audio::{
                DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole, IMMNotificationClient,
                IMMNotificationClient_Impl, PKEY_AudioEngine_DeviceFormat,
            },
        },
        core::{PCWSTR, Result, implement},
    };

    use super::CHANGES;

    /// Is called on threads of Windows, and may not wait there.
    #[implement(IMMNotificationClient)]
    pub struct Ear;

    fn count(id: PCWSTR) {
        if id.is_null() {
            return;
        }
        // SAFETY: Windows gives a text that ends with a zero and stays until the call
        // returns.
        if let Ok(id) = unsafe { id.to_string() } {
            let mut changes = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
            *changes.get_or_insert_default().entry(id).or_default() += 1;
        }
    }

    impl IMMNotificationClient_Impl for Ear_Impl {
        fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> Result<()> {
            if state == DEVICE_STATE_ACTIVE {
                count(*id);
            }
            Ok(())
        }

        fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
            Ok(())
        }

        fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
            Ok(())
        }

        fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _id: &PCWSTR) -> Result<()> {
            Ok(())
        }

        fn OnPropertyValueChanged(&self, id: &PCWSTR, key: &PROPERTYKEY) -> Result<()> {
            if *key == PKEY_AudioEngine_DeviceFormat {
                count(*id);
            }
            Ok(())
        }
    }
}
