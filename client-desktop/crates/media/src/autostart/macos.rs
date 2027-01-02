//! A launch agent of the person. macOS reads it at the next sign-in, lists it under
//! "Login Items", and tells them once that it is there.

use std::{env, path::PathBuf};

// Whether someone switched the entry off in the settings of macOS is nothing that macOS
// says, so one that is there counts.
pub use super::file::{read, remove, write};

pub type Place = PathBuf;

const LABEL: &str = "inupm.start";

pub fn place() -> Option<Place> {
    let home = PathBuf::from(env::var_os("HOME")?);
    Some(home.join(format!("Library/LaunchAgents/{LABEL}.plist")))
}

/// `AbandonProcessGroup`: what the application started goes on after it ends.
pub fn entry(program: &str, argument: &str) -> String {
    let program = program
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{program}</string>
		<string>{argument}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>AbandonProcessGroup</key>
	<true/>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::{fs, path::Path, process::Command};

    pub fn place() -> Place {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or_default().replace("::", "-");
        let folder = env::temp_dir().join(format!("inupm-autostart-{}-{name}", std::process::id()));
        folder.join("agents/inupm.start.plist")
    }

    pub fn switch_off_elsewhere(place: &Path) {
        remove(place).expect("it is there");
    }

    pub fn clean(place: &Path) {
        let folder = place.ancestors().nth(2).expect("the folder of the test");
        fs::remove_dir_all(folder).expect("it is there");
    }

    #[test]
    fn macos_understands_the_entry() {
        let path = place();
        write(&path, &entry("/Applications/A & <B>/inupm", "--background")).expect("writable");
        let read = Command::new("/usr/bin/plutil")
            .args(["-extract", "ProgramArguments.0", "raw", "-o", "-"])
            .arg(&path)
            .output()
            .expect("plutil");
        let program = String::from_utf8_lossy(&read.stdout);
        assert_eq!(program.trim_end(), "/Applications/A & <B>/inupm");
        clean(&path);
    }
}
