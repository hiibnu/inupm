//! How much waits, on the icon in the Dock.

use std::{cell::Cell, ffi::CStr};

use block2::RcBlock;
use objc2::{
    MainThreadMarker, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool},
};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSBundle, NSString};

/// More than this is only "a lot".
const MOST: usize = 99;
const CENTER: &CStr = c"UNUserNotificationCenter";
/// `UNAuthorizationOptions`: badge, sound, and alert.
const WANTED: usize = 0b111;

/// The Dock forgets it when the application ends.
#[derive(Default)]
pub struct Badge {
    shown: Cell<usize>,
    is_allowed: Cell<bool>,
}

impl Badge {
    /// Nothing waits with zero. Only the main thread can show it.
    pub fn show(&self, count: usize) {
        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        if self.shown.replace(count) == count {
            return;
        }
        if !self.is_allowed.replace(true) {
            ask();
        }
        let label = label(count).map(|it| NSString::from_str(&it));
        let tile = NSApplication::sharedApplication(main).dockTile();
        tile.setBadgeLabel(label.as_deref());
    }
}

fn label(count: usize) -> Option<String> {
    match count {
        0 => None,
        1..=MOST => Some(count.to_string()),
        _ => Some(format!("{MOST}+")),
    }
}

/// macOS hides the count of an application that may send notifications but never
/// asked for a count too, and GPUI asks only for the other two. People are asked
/// once for all of them, with the first thing that waits.
fn ask() {
    // macOS ends a program that asks without being a packaged application.
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return;
    }
    let Some(center) = AnyClass::get(CENTER) else {
        return;
    };
    let answered = RcBlock::new(|_: Bool, _: *mut AnyObject| {});
    // SAFETY: Both methods exist since macOS 10.14 and have these types. The center
    // copies the block, which holds nothing and may run on any thread.
    #[expect(unsafe_code, reason = "the types of the messages are not checked")]
    unsafe {
        let center: Retained<AnyObject> = msg_send![center, currentNotificationCenter];
        let _: () = msg_send![
            &*center,
            requestAuthorizationWithOptions: WANTED,
            completionHandler: &*answered,
        ];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lot_is_short_and_nothing_is_not_shown() {
        assert_eq!(label(0), None);
        assert_eq!(label(99).as_deref(), Some("99"));
        assert_eq!(label(100).as_deref(), Some("99+"));
    }
}
