//! The sessions of this computer: the one that is in use, and those that the
//! server still has to end. The Keychain of the system holds them, and nothing
//! else ever writes one down. All of it runs on one thread of its own, because
//! the Keychain may ask the person first.

use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    thread::Builder,
};

use inupm_protocol::Secret;
use serde::{Deserialize, Serialize};

use super::{
    address::Address,
    mailbox::{Sender, mailbox},
};
use crate::{APP_NAME, store};

const KEYCHAIN: &str = "INUPM_KEYCHAIN";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<Secret>,
    /// Signed out here, and not yet at the server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ended: Vec<Secret>,
}

/// It could not be read or written. Never says more, because a message of the
/// system can quote what it was about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the place for the session does not open")]
pub struct Shut;

/// Where they are.
#[derive(Clone, Debug)]
enum Place {
    /// Under the address of the server.
    Keychain(String),
    /// For work on the application itself.
    File(PathBuf),
    /// Without a folder nothing survives this run.
    Nowhere(Option<Keys>),
}

enum Job {
    Read(Sender<Result<Keys, Shut>>),
    Write(Keys, Sender<Result<(), Shut>>),
}

pub struct KeyRing {
    jobs: Option<SyncSender<Job>>,
}

impl Place {
    fn of(address: &Address, folder: Option<PathBuf>) -> Self {
        let is_asked = std::env::var(KEYCHAIN).is_ok_and(|it| it == "1");
        if cfg!(not(debug_assertions)) || is_asked && cfg!(not(test)) {
            return Self::Keychain(address.server().to_string());
        }
        folder.map_or(Self::Nowhere(None), |folder| {
            Self::File(folder.join(store::KEYS))
        })
    }

    fn read(&self) -> Result<Keys, Shut> {
        let found = match self {
            Self::Keychain(server) => match entry(server)?.get_secret() {
                Ok(found) => Some(found),
                Err(keyring::Error::NoEntry) => None,
                Err(_) => return Err(Shut),
            },
            Self::File(path) => store::read_private(path).map_err(|_| Shut)?,
            Self::Nowhere(keys) => return Ok(keys.clone().unwrap_or_default()),
        };
        found.map_or(Ok(Keys::default()), |found| {
            serde_json::from_slice(&found).map_err(|_| Shut)
        })
    }

    fn write(&mut self, keys: &Keys) -> Result<(), Shut> {
        let is_empty = *keys == Keys::default();
        let bytes = serde_json::to_vec(keys).map_err(|_| Shut)?;
        match self {
            Self::Keychain(server) => {
                let entry = entry(server)?;
                // Written over first, because deleting does not tell whether it
                // worked.
                entry.set_secret(&bytes).map_err(|_| Shut)?;
                if is_empty {
                    _ = entry.delete_credential();
                }
                Ok(())
            }
            Self::File(path) => store::write_private(path, &bytes).map_err(|_| Shut),
            Self::Nowhere(kept) => {
                *kept = Some(keys.clone());
                Ok(())
            }
        }
    }
}

fn entry(server: &str) -> Result<keyring::Entry, Shut> {
    if cfg!(not(target_os = "macos")) {
        // There `keyring` was built without a store and would only pretend.
        return Err(Shut);
    }
    keyring::Entry::new(APP_NAME, server).map_err(|_| Shut)
}

impl KeyRing {
    pub fn new(address: &Address, folder: Option<PathBuf>) -> Self {
        // One that runs and those that follow. Nobody signs in faster.
        let (jobs, wanted) = sync_channel(16);
        let mut place = Place::of(address, folder);
        let run = move || work(&mut place, &wanted);
        let started = Builder::new().name("sessions".into()).spawn(run);
        Self {
            jobs: started.ok().map(|_| jobs),
        }
    }

    pub fn read(&self) -> impl Future<Output = Result<Keys, Shut>> + use<> {
        self.ask(Job::Read)
    }

    /// In the order they were asked for.
    pub fn write(&self, keys: Keys) -> impl Future<Output = Result<(), Shut>> + use<> {
        self.ask(|done| Job::Write(keys, done))
    }

    fn ask<T, J: FnOnce(Sender<Result<T, Shut>>) -> Job>(
        &self,
        job: J,
    ) -> impl Future<Output = Result<T, Shut>> + use<T, J> {
        let (done, mut heard) = mailbox(1);
        let jobs = self.jobs.as_ref();
        let is_asked = jobs.is_some_and(|jobs| jobs.try_send(job(done)).is_ok());
        async move {
            let answer = if is_asked { heard.next().await } else { None };
            answer.unwrap_or(Err(Shut))
        }
    }
}

fn work(place: &mut Place, wanted: &Receiver<Job>) {
    for job in wanted {
        // False means that nobody wants to know any more.
        match job {
            Job::Read(done) => _ = done.send(place.read()),
            Job::Write(keys, done) => _ = done.send(place.write(&keys)),
        }
    }
}
