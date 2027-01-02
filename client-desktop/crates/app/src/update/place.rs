//! Where this copy of the application is, and how another one takes its place.

use std::{
    env,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::Command,
};

/// Beside the application, because only there a rename moves it.
const STAGING: &str = ".inupm-update";
const DOWNLOAD: &str = "download";
/// The application inside of what was unpacked.
const NEW: &str = if cfg!(target_os = "macos") {
    "new/inupm.app"
} else if cfg!(windows) {
    "new/inupm.exe"
} else {
    "new/bin/inupm"
};

pub struct Place {
    /// The application as people see it, which is a folder on macOS.
    target: PathBuf,
    staging: PathBuf,
}

impl Place {
    /// Call it before anything was replaced: Linux then names another file.
    pub fn find() -> Option<Self> {
        Self::of(&env::current_exe().ok()?)
    }

    /// `None` where it has no lasting place.
    fn of(program: &Path) -> Option<Self> {
        let mut parts = program.components();
        if parts.any(|it| it.as_os_str() == "AppTranslocation") {
            return None;
        }
        let target = if cfg!(target_os = "macos") {
            let mut around = program.ancestors();
            around.find(|it| it.extension().is_some_and(|it| it == "app"))?
        } else {
            program
        };
        Some(Self {
            target: target.to_owned(),
            staging: target.parent()?.join(STAGING),
        })
    }

    pub fn target(&self) -> &Path {
        &self.target
    }

    /// An error means that it is not there, or that the next start tries again.
    pub fn clear(&self) {
        _ = fs::remove_dir_all(&self.staging);
    }

    /// Makes room for a download.
    pub fn prepare(&self) -> io::Result<File> {
        self.clear();
        if cfg!(target_os = "macos") {
            // A folder moves only if its own rights allow it, and another account may
            // have put it there.
            let mut tool = Command::new("/bin/test");
            if !tool.arg("-w").arg(&self.target).status()?.success() {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        fs::create_dir(&self.staging)?;
        File::create_new(self.staging.join(DOWNLOAD))
    }

    /// The tools of the system know how: links, rights, and signatures stay as they are.
    pub fn unpack(&self) -> io::Result<()> {
        let (download, new) = (self.staging.join(DOWNLOAD), self.staging.join("new"));
        fs::create_dir(&new)?;
        if cfg!(windows) {
            return fs::rename(download, self.staging.join(NEW));
        }
        let mut tool = if cfg!(target_os = "macos") {
            let mut tool = Command::new("/usr/bin/ditto");
            tool.args(["-x", "-k"]).arg(&download).arg(&new);
            tool
        } else {
            let mut tool = Command::new("tar");
            tool.arg("-xzf").arg(&download).arg("-C").arg(&new);
            tool
        };
        if !tool.status()?.success() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        fs::metadata(self.staging.join(NEW))?;
        fs::remove_file(download)
    }

    /// The application never changes while it runs, so this is the last thing it does.
    pub fn install(&self) -> io::Result<()> {
        let new = self.staging.join(NEW);
        fs::metadata(&new)?;
        if cfg!(target_os = "linux") {
            return fs::rename(new, &self.target);
        }
        // Neither a folder nor a program that runs can be replaced in one step.
        let old = self.staging.join("old");
        fs::rename(&self.target, &old)?;
        fs::rename(new, &self.target).inspect_err(|_| {
            // Nothing more can be done if this fails too.
            _ = fs::rename(&old, &self.target);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process;

    /// Where the program is inside of `target`.
    const INSIDE: &str = if cfg!(target_os = "macos") {
        "inupm.app/Contents/MacOS/inupm"
    } else {
        "inupm"
    };

    fn program(folder: &Path, words: &str) -> PathBuf {
        let program = folder.join(INSIDE);
        fs::create_dir_all(program.parent().expect("a folder")).expect("writable");
        fs::write(&program, words).expect("writable");
        program
    }

    /// Packs a program like `client-release.yml`, and puts it where a download goes.
    fn pack(place: &Place, folder: &Path) {
        drop(place.prepare().expect("writable"));
        let download = place.staging.join(DOWNLOAD);
        if cfg!(windows) {
            fs::write(download, "new").expect("writable");
            return;
        }
        let source = folder.join("source");
        let mut tool = if cfg!(target_os = "macos") {
            program(&source, "new");
            let mut tool = Command::new("/usr/bin/ditto");
            tool.args(["-c", "-k", "--keepParent"]);
            tool.arg(source.join("inupm.app")).arg(download);
            tool
        } else {
            program(&source.join("bin"), "new");
            let mut tool = Command::new("tar");
            tool.arg("-czf").arg(download).arg("-C").arg(&source);
            tool.arg("bin");
            tool
        };
        assert!(tool.status().expect("it is there").success());
    }

    #[test]
    fn a_new_version_takes_the_place_of_the_old_one() {
        let folder = env::temp_dir().join(format!("inupm-place-{}", process::id()));
        let program = program(&folder, "old");
        let place = Place::of(&program).expect("a place");
        let read = || fs::read_to_string(&program).expect("it is there");

        // Nothing came, so nothing changes.
        assert!(place.install().is_err());
        assert_eq!(read(), "old");

        pack(&place, &folder);
        place.unpack().expect("whole");
        assert_eq!(read(), "old");
        place.install().expect("writable");
        assert_eq!(read(), "new");

        place.clear();
        assert!(!place.staging.exists());

        drop(place.prepare().expect("writable"));
        if !cfg!(windows) {
            assert!(place.unpack().is_err(), "an empty file is no archive");
        }
        fs::remove_dir_all(&folder).expect("it is there");
    }

    #[test]
    fn a_copy_that_macos_moved_aside_has_no_place() {
        let moved = "/private/var/folders/x/AppTranslocation/1/d/inupm.app/Contents/MacOS/inupm";
        assert!(Place::of(Path::new(moved)).is_none());
    }
}
