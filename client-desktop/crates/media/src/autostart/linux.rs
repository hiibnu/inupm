//! A file that every desktop with the autostart folder of freedesktop.org reads.

use std::{
    env, io,
    path::{Path, PathBuf},
};

use super::file;
pub use super::file::{remove, write};

pub type Place = PathBuf;

pub fn place() -> Option<Place> {
    let settings = env::var_os("XDG_CONFIG_HOME").filter(|it| !it.is_empty());
    let settings = match settings {
        Some(settings) => PathBuf::from(settings),
        None => PathBuf::from(env::var_os("HOME")?).join(".config"),
    };
    Some(settings.join("autostart/inupm.desktop"))
}

pub fn entry(program: &str, argument: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=inupm\n\
         Icon=inupm\n\
         Exec={} {argument}\n\
         X-GNOME-Autostart-enabled=true\n",
        quoted(program)
    )
}

/// A backslash is taken away twice: once as in every value, and once inside the quotes.
fn quoted(program: &str) -> String {
    let mut quoted = String::from("\"");
    for letter in program.chars() {
        match letter {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str(r"\\");
                quoted.push(letter);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(letter),
        }
    }
    quoted.push('"');
    quoted
}

/// The entry, unless the settings of the desktop switched it off.
pub fn read(place: &Path) -> io::Result<Option<String>> {
    let entry = file::read(place)?;
    Ok(entry.filter(|entry| {
        let mut lines = entry.lines().map(str::trim);
        !lines.any(|it| matches!(it, "Hidden=true" | "X-GNOME-Autostart-enabled=false"))
    }))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::fs;

    pub fn place() -> Place {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or_default().replace("::", "-");
        let folder = env::temp_dir().join(format!("inupm-autostart-{}-{name}", std::process::id()));
        folder.join("autostart/inupm.desktop")
    }

    pub fn switch_off_elsewhere(place: &Path) {
        let entry = fs::read_to_string(place).expect("it is there");
        fs::write(place, entry + "Hidden=true\n").expect("writable");
    }

    pub fn clean(place: &Path) {
        let folder = place.ancestors().nth(2).expect("the folder of the test");
        fs::remove_dir_all(folder).expect("it is there");
    }

    #[test]
    fn a_path_keeps_its_signs() {
        assert_eq!(quoted("/opt/a b/inupm"), r#""/opt/a b/inupm""#);
        assert_eq!(quoted(r#"/a$b"c\d%u"#), r#""/a\\$b\\"c\\\\d%%u""#);
    }
}
