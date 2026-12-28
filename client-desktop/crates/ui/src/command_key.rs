/// The key that gives commands, as people know it: `Cmd` on macOS, `Ctrl`
/// everywhere else.
pub const COMMAND_KEY: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

/// A shortcut with the key that gives commands: `cmd!("shift-f")`. A macro,
/// because `KeyBinding::new` takes only literals and panics on `secondary-`.
#[macro_export]
macro_rules! cmd {
    ($keys:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $keys)
        } else {
            concat!("ctrl-", $keys)
        }
    };
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Keystroke, Modifiers};

    #[test]
    fn a_command_uses_the_key_of_the_system() {
        let keys = Keystroke::parse(cmd!("shift-f")).expect("a valid keystroke");
        let is_mac = cfg!(target_os = "macos");
        let wanted = Modifiers {
            platform: is_mac,
            control: !is_mac,
            shift: true,
            ..Modifiers::default()
        };
        assert_eq!((keys.modifiers, keys.key.as_str()), (wanted, "f"));
        // The key itself may be a hyphen.
        let zoom = Keystroke::parse(cmd!("-")).expect("a valid keystroke");
        assert_eq!(zoom.key, "-");
    }
}
