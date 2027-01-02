//! What this computer is called, and where else the account is signed in.

use std::{
    env::{self, consts::OS},
    fs,
    process::Command,
};

use gpui_kit::{Context, Task};
use inupm_protocol::{
    Device, Devices, Done, EndDevice, System,
    http::{DEVICE_END, DEVICES, THIS_DEVICE},
    limits,
};

use super::{Failure, Remote, ask::apart};

/// What the system says about this computer. It may have to ask another program.
fn this_device() -> Device {
    let system = match OS {
        "macos" => System::Macos,
        "windows" => System::Windows,
        "linux" => System::Linux,
        _ => System::Unknown,
    };
    Device {
        system,
        name: clean(&computer_name().unwrap_or_default()),
    }
}

fn computer_name() -> Option<String> {
    if cfg!(test) {
        return Some("Komputer uji".into());
    }
    match OS {
        "macos" => {
            let mut ask = Command::new("/usr/sbin/scutil");
            let told = ask.args(["--get", "ComputerName"]).output().ok()?;
            String::from_utf8(told.stdout).ok()
        }
        "windows" => env::var("COMPUTERNAME").ok(),
        "linux" => fs::read_to_string("/proc/sys/kernel/hostname").ok(),
        _ => None,
    }
}

/// As the server takes it.
fn clean(name: &str) -> String {
    let plain: String = name
        .chars()
        .map(|it| if it.is_control() { ' ' } else { it })
        .collect();
    let short = limits::clean_title(&plain);
    let short: String = short.chars().take(limits::DEVICE_NAME).collect();
    short.trim_end().to_owned()
}

impl Remote {
    /// Tells the server what the session is on, once in each run. An older
    /// server has no use for it, and nothing depends on it.
    pub(super) fn name_device(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        if self.named.replace(session) == Some(session) {
            return;
        }
        let naming = apart("inupm device", this_device);
        self.run_errand(cx, async move |this, cx| {
            let Some(device) = naming.await else {
                return;
            };
            let asked = this.update(cx, |this, _| {
                let asker = &this.asker;
                asker.post::<Done, _>(THIS_DEVICE, Some(session), &device)
            });
            if let Ok(asked) = asked {
                _ = asked.await;
            }
        });
    }

    pub fn ask_devices(&self, cx: &mut Context<Self>) -> Task<Result<Devices, Failure>> {
        self.get(DEVICES, cx)
    }

    /// Signs the account out on another device.
    pub fn end_device(&self, id: u64, cx: &mut Context<Self>) -> Task<Result<Done, Failure>> {
        self.post(DEVICE_END, &EndDevice { id }, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_short_line() {
        assert_eq!(clean(" Mac\tRani\n"), "Mac Rani");
        assert_eq!(clean("\u{7}"), "");
        let long = format!("{} b", "a".repeat(limits::DEVICE_NAME - 1));
        assert_eq!(clean(&long), "a".repeat(limits::DEVICE_NAME - 1));
    }
}
