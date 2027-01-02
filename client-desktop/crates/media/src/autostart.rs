//! Opens the application when someone signs in to the computer. The system keeps the
//! only note of it, which people can also change there, so nothing else remembers it.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::{env, io, path::Path};

#[cfg(target_os = "linux")]
use self::linux as system;
#[cfg(target_os = "macos")]
use self::macos as system;
#[cfg(windows)]
use self::windows as system;
use system::Place;

#[derive(Debug, thiserror::Error)]
pub enum AutostartError {
    /// macOS runs an application that was never moved out of its download from a
    /// place that is another one each time.
    #[error("the application has no lasting place yet")]
    NotInstalled,
    #[error(transparent)]
    System(#[from] io::Error),
}

/// Everything in it waits for the disk or the system.
pub struct Autostart {
    place: Place,
    /// How the system starts this copy of the application.
    entry: String,
    is_installed: bool,
}

impl Autostart {
    /// The application hears `argument` when the system starts it. `None` if it cannot
    /// say where it is.
    pub fn new(argument: &str) -> Option<Self> {
        let program = env::current_exe().ok()?;
        Self::of(system::place()?, &program, argument)
    }

    fn of(place: Place, program: &Path, argument: &str) -> Option<Self> {
        let mut parts = program.components();
        let is_installed = !parts.any(|it| it.as_os_str() == "AppTranslocation");
        let program = program.to_str()?;
        if program.contains(char::is_control) {
            return None;
        }
        Some(Self {
            place,
            entry: system::entry(program, argument),
            is_installed,
        })
    }

    pub fn is_on(&self) -> io::Result<bool> {
        Ok(system::read(&self.place)?.is_some())
    }

    pub fn set(&self, is_on: bool) -> Result<(), AutostartError> {
        if !is_on {
            return Ok(system::remove(&self.place)?);
        }
        if !self.is_installed {
            return Err(AutostartError::NotInstalled);
        }
        Ok(system::write(&self.place, &self.entry)?)
    }

    /// The application may have moved since. What was switched off stays off.
    pub fn mend(&self) -> io::Result<()> {
        let known = system::read(&self.place)?;
        if self.is_installed && known.is_some_and(|known| known != self.entry) {
            system::write(&self.place, &self.entry)?;
        }
        Ok(())
    }
}

/// A file that may be missing.
#[cfg(unix)]
mod file {
    use std::{fs, io, path::Path};

    pub fn read(path: &Path) -> io::Result<Option<String>> {
        match fs::read(path) {
            Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn write(path: &Path, content: &str) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(path, content)
    }

    pub fn remove(path: &Path) -> io::Result<()> {
        match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

// They never touch what the system reads.
#[cfg(test)]
mod tests {
    use super::*;

    const ARGUMENT: &str = "--background";

    #[test]
    fn it_is_on_until_it_is_switched_off_and_follows_the_application() {
        let place = system::tests::place();
        let of = |program| Autostart::of(place.clone(), Path::new(program), ARGUMENT);
        let here = of("/opt/Tim & Co/inupm").expect("a good path");
        here.set(false).expect("nothing was there");
        here.mend().expect("nothing is there");
        assert!(!here.is_on().expect("readable"));

        here.set(true).expect("writable");
        assert!(here.is_on().expect("readable"));
        let moved = of("/opt/inupm").expect("a good path");
        moved.mend().expect("writable");
        let known = system::read(&place).expect("readable");
        assert_eq!(known.as_ref(), Some(&moved.entry));

        system::tests::switch_off_elsewhere(&place);
        moved.mend().expect("writable");
        assert!(!moved.is_on().expect("readable"));
        moved.set(true).expect("writable");
        assert!(moved.is_on().expect("readable"));
        moved.set(false).expect("writable");
        assert!(!moved.is_on().expect("readable"));
        system::tests::clean(&place);
    }

    #[test]
    fn a_place_that_does_not_last_is_never_noted() {
        let place = system::tests::place();
        let program = "/private/var/folders/x/AppTranslocation/1/d/inupm.app/Contents/MacOS/inupm";
        let here = Autostart::of(place.clone(), Path::new(program), ARGUMENT).expect("a path");
        assert!(matches!(here.set(true), Err(AutostartError::NotInstalled)));
        assert!(!here.is_on().expect("readable"));
        assert!(Autostart::of(place, Path::new("/opt/a\nb"), ARGUMENT).is_none());
    }
}
