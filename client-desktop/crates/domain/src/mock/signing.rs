//! Ways to try signing in, since no server sends a code to anyone.

use std::{sync::Arc, time::Instant};

use super::{ACCOUNT, workspace};
use crate::{GoogleReply, Workspace};

/// What an example address leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Example {
    /// It has workspaces.
    Registered,
    /// Someone asked it to come, and it has none yet.
    Invited,
    /// Nobody knows it.
    New,
}

/// The sample on a computer where nobody signed in before.
pub fn first_start() -> Workspace {
    let mut data = workspace();
    data.sign_out();
    data.account.email = "".into();
    data
}

/// One address for every way in, as things are now. Nobody may be invited.
pub fn examples(data: &Workspace) -> Vec<(Example, Arc<str>)> {
    let is_known = |email: &str| data.all().any(|it| *it.owner == *email);
    let waiting = data.all().flat_map(Workspace::invites);
    let waiting = waiting.filter(|it| !is_known(&it.email));
    let invited = waiting.max_by_key(|it| (it.at, it.id.0));
    let is_asked = |email: &str| {
        let mut all = data.all().flat_map(Workspace::invites);
        all.any(|it| *it.email == *email)
    };
    let new = (1_u32..).map(|number| match number {
        1 => "baru@contoh.example".to_owned(),
        more => format!("baru{more}@contoh.example"),
    });
    let mut new = new;
    let new = new.find(|email| !is_known(email) && !is_asked(email));
    let invited = invited.map(|it| (Example::Invited, it.email.clone()));
    [(Example::Registered, ACCOUNT.into())]
        .into_iter()
        .chain(invited)
        .chain(new.map(|email| (Example::New, email.into())))
        .collect()
}

/// What Google would answer for one of them.
pub fn google_account(example: Example, email: Arc<str>) -> GoogleReply {
    let name = match example {
        Example::Registered => "Bima Saputra",
        Example::Invited => "Sekar Ayu",
        Example::New => "Raka Wibawa",
    };
    GoogleReply::Account {
        email,
        name: name.into(),
    }
}

/// Goes through every step for an address that has a workspace, into the one
/// that was open last.
pub fn sign_in(data: &mut Workspace, email: &str) -> bool {
    let code = data.request_code(email, None, Instant::now());
    let who = code.and_then(|mut code| data.check_code(&mut code, "123456"));
    let Ok(who) = who else {
        return false;
    };
    let last = data.found_by(&who).workspaces.first().map(|it| it.id);
    last.is_some_and(|last| data.sign_in(&who, last))
}
