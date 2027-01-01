//! Keeps macOS from slowing the application down during a call, and from letting news
//! wait while its windows are out of sight.

use objc2::{
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString, ns_string};

/// While it lives, App Nap leaves the application alone.
pub struct Awake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

// SAFETY: It is only a token. `NSProcessInfo` is safe to use from every thread, and
// nothing but `endActivity` ever takes the token.
#[expect(unsafe_code, reason = "the type is only not marked as sendable")]
unsafe impl Send for Awake {}

impl Awake {
    /// The computer does not fall asleep by itself either. Without it a call whose
    /// window lay behind others for half a minute went from 30 pictures a second to
    /// 6. The screen may still go dark.
    pub(crate) fn during_a_call() -> Self {
        Self::because(ns_string!("A call"), NSActivityOptions::UserInitiated)
    }

    /// Timers and the network go on behind hidden windows. The computer may sleep.
    pub fn for_news() -> Self {
        let options = NSActivityOptions::UserInitiatedAllowingIdleSystemSleep;
        Self::because(ns_string!("Messages and reminders"), options)
    }

    fn because(reason: &NSString, options: NSActivityOptions) -> Self {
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
