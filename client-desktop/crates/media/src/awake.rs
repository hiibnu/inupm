//! Keeps macOS from slowing the application down during a call.

use objc2::{
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, ns_string};

/// While it lives, the computer does not fall asleep by itself, and App Nap leaves
/// the application alone. Without it a call whose window lay behind others for half
/// a minute went from 30 pictures a second to 6. The screen may still go dark.
pub(crate) struct Awake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

// SAFETY: It is only a token. `NSProcessInfo` is safe to use from every thread, and
// nothing but `endActivity` ever takes the token.
#[expect(unsafe_code, reason = "the type is only not marked as sendable")]
unsafe impl Send for Awake {}

impl Awake {
    pub fn new() -> Self {
        let reason = ns_string!("A call");
        let options = NSActivityOptions::UserInitiated;
        Self(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, reason))
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: The token comes from `beginActivityWithOptions_reason`, and ends once.
        #[expect(unsafe_code, reason = "the type of the token is not checked")]
        unsafe {
            NSProcessInfo::processInfo().endActivity(&self.0);
        }
    }
}
