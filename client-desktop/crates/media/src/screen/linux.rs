//! What has to be so before WebRTC may look at a screen.

use std::{
    ffi::{CStr, c_char, c_int, c_void},
    sync::OnceLock,
};

/// WebRTC loads them when it first calls them, also on Wayland, and ends the whole
/// application if one is missing.
const NEEDED: [&CStr; 8] = [
    c"libX11.so.6",
    c"libXcomposite.so.1",
    c"libXdamage.so.1",
    c"libXext.so.6",
    c"libXfixes.so.3",
    c"libXrandr.so.2",
    c"libdrm.so.2",
    c"libgbm.so.1",
];

type Handler = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;

#[expect(unsafe_code, reason = "functions of the C library")]
unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

const RTLD_NOW: c_int = 2;

/// Whether everything is there. Looks once, and has to come before every capturer.
pub(super) fn is_ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| {
        let all = NEEDED.map(load);
        let is_ready = all.iter().all(|it| !it.is_null());
        is_ready && prepare(all[0])
    })
}

/// It stays loaded, so WebRTC gets the same one.
fn load(name: &CStr) -> *mut c_void {
    // SAFETY: A library of the system under its public name, as WebRTC loads it.
    #[expect(unsafe_code, reason = "loads a library")]
    unsafe {
        dlopen(name.as_ptr(), RTLD_NOW)
    }
}

/// A window can go while WebRTC asks about it. Xlib ends the whole application for
/// that unless somebody else handles its errors. Older ones also have to know that
/// one thread may list windows while another shares one. GPUI does not use Xlib.
fn prepare(x11: *mut c_void) -> bool {
    extern "C" fn ignore(_display: *mut c_void, _error: *mut c_void) -> c_int {
        0
    }

    // SAFETY: The library is loaded and stays so. Xlib has had these functions with
    // these types for ever, and the handler touches nothing.
    #[expect(unsafe_code, reason = "calls functions of a library")]
    unsafe {
        let threads = dlsym(x11, c"XInitThreads".as_ptr());
        let set = dlsym(x11, c"XSetErrorHandler".as_ptr());
        if threads.is_null() || set.is_null() {
            return false;
        }
        let threads: unsafe extern "C" fn() -> c_int = std::mem::transmute(threads);
        threads();
        let set: unsafe extern "C" fn(Option<Handler>) -> Option<Handler> =
            std::mem::transmute(set);
        set(Some(ignore));
    }
    true
}
