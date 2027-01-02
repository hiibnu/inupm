//! The only place that knows both the simulation of signing in and a server.
//! The simulation answers at once, and a server later.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{App, Entity, SharedString};
use inupm_domain::{
    CODE_DIGITS, Found, GoogleProblem, SignInCode, SignInProblem, Verified, Workspace,
};
use inupm_protocol::{AccountInfo, CodeCheck, Secret, limits::clean_email, sign_in};
use inupm_ui::{text, text_count, text_with};

use crate::remote::{self, Failure, Remote, Reply};

pub enum Door {
    Simulated,
    Server(Entity<Remote>),
}

/// The code that was sent last.
#[derive(Clone, Debug)]
pub enum Sent {
    Simulated(SignInCode),
    Server {
        email: Arc<str>,
        attempt: Secret,
        sent: Instant,
    },
}

/// Someone who proved their address.
#[derive(Clone, Debug)]
pub enum Who {
    Simulated(Verified),
    Server(AccountInfo),
}

/// Whoever was let in, and what the address leads to.
#[derive(Clone, Debug)]
pub struct Inside {
    pub who: Who,
    pub found: Found,
}

impl Sent {
    pub fn email(&self) -> &Arc<str> {
        match self {
            Self::Simulated(code) => code.email(),
            Self::Server { email, .. } => email,
        }
    }

    /// Seconds until another code may be asked for.
    pub fn wait(&self, now: Instant) -> u64 {
        match self {
            Self::Simulated(code) => code.wait(now),
            Self::Server { sent, .. } => {
                let past = now.saturating_duration_since(*sent);
                let left = Duration::from_secs(sign_in::RESEND_SECONDS.into()).saturating_sub(past);
                left.as_millis().div_ceil(1000).try_into().unwrap_or(0)
            }
        }
    }
}

impl Who {
    pub fn email(&self) -> &str {
        match self {
            Self::Simulated(who) => who.email(),
            Self::Server(who) => &who.email,
        }
    }

    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Simulated(who) => who.name().map(|it| &**it),
            Self::Server(who) => who.name.as_deref(),
        }
    }
}

impl From<remote::Inside> for Inside {
    fn from(inside: remote::Inside) -> Self {
        Self {
            who: Who::Server(inside.who),
            found: inside.found,
        }
    }
}

impl Door {
    pub fn of_this_run(cx: &App) -> Self {
        remote::current(cx).map_or(Self::Simulated, Self::Server)
    }

    pub fn server(&self) -> Option<&Entity<Remote>> {
        match self {
            Self::Simulated => None,
            Self::Server(remote) => Some(remote),
        }
    }

    pub fn offers_google(&self, cx: &App) -> bool {
        let remote = self.server();
        remote.is_none_or(|remote| remote.read(cx).offers_google())
    }

    pub fn send_code(
        &self,
        email: &str,
        last: Option<&Sent>,
        data: &Entity<Workspace>,
        cx: &mut App,
    ) -> Reply<Result<Sent, SignInProblem>> {
        let now = cx.background_executor().now();
        let remote = match self {
            Self::Simulated => {
                let last = match last {
                    Some(Sent::Simulated(code)) => Some(code),
                    _ => None,
                };
                let sent = data.read(cx).request_code(email, last, now);
                return Reply::Now(sent.map(Sent::Simulated));
            }
            Self::Server(remote) => remote,
        };
        let Some(email) = clean_email(email) else {
            return Reply::Now(Err(SignInProblem::NotAnAddress));
        };
        let last = last.filter(|it| **it.email() == *email);
        if let Some(last) = last.filter(|it| it.wait(now) > 0) {
            // Another one would not be sent yet.
            return Reply::Now(Ok(last.clone()));
        }
        let again = last.and_then(|it| match it {
            Sent::Server { attempt, .. } => Some(*attempt),
            Sent::Simulated(_) => None,
        });
        let asked = remote.update(cx, |remote, cx| remote.send_code(email.clone(), again, cx));
        Reply::Later(cx.spawn(async move |cx| {
            let attempt = asked.await?;
            Ok(Sent::Server {
                email: email.into(),
                attempt,
                sent: cx.background_executor().now(),
            })
        }))
    }

    pub fn check_code(
        &self,
        sent: &mut Sent,
        typed: &str,
        data: &Entity<Workspace>,
        cx: &mut App,
    ) -> Reply<Result<Inside, SignInProblem>> {
        let (remote, sent) = match (self, sent) {
            (_, Sent::Simulated(code)) => {
                let data = data.read(cx);
                let inside = data.check_code(code, typed).map(|who| Inside {
                    found: data.found_by(&who),
                    who: Who::Simulated(who),
                });
                return Reply::Now(inside);
            }
            (Self::Server(remote), Sent::Server { email, attempt, .. }) => {
                (remote, (email.to_string(), *attempt))
            }
            (Self::Simulated, Sent::Server { .. }) => {
                return Reply::Now(Err(SignInProblem::Expired));
            }
        };
        if typed.len() != CODE_DIGITS || !typed.bytes().all(|it| it.is_ascii_digit()) {
            return Reply::Now(Err(SignInProblem::Short));
        }
        let (email, attempt) = sent;
        let check = CodeCheck {
            attempt,
            email,
            code: typed.to_owned(),
        };
        let asked = remote.update(cx, |remote, cx| remote.check_code(&check, cx));
        Reply::Later(cx.spawn(async move |_| asked.await.map(Inside::from)))
    }

    /// Opens the browser and waits for its answer. `None` in the simulation,
    /// whose answers stand below the card.
    pub fn ask_google(&self, cx: &mut App) -> Option<Reply<Result<Inside, GoogleProblem>>> {
        let remote = self.server()?;
        let asked = remote.update(cx, |_, cx| Remote::ask_google(cx));
        let asked = cx.spawn(async move |_| asked.await.map(Inside::from));
        Some(Reply::Later(asked))
    }
}

/// For how long the server takes no more of something.
pub fn wait_words(seconds: u32) -> SharedString {
    let minutes = u64::from(seconds.div_ceil(60).max(1));
    if minutes > 90 {
        let hours = minutes.div_ceil(60);
        return text_with("welcome.too_many_hours", "count", &hours.to_string());
    }
    text_count("welcome.too_many_one", "welcome.too_many", minutes)
}

/// Why a workspace is not made.
pub fn create_words(failure: Failure) -> SharedString {
    match failure {
        Failure::Unavailable => text("welcome.closed"),
        other => enter_words(other),
    }
}

/// Why someone does not get into a workspace.
pub fn enter_words(failure: Failure) -> SharedString {
    match failure {
        Failure::Unreachable => text("welcome.enter_offline"),
        Failure::TooMany(wait) => wait_words(wait),
        Failure::Unavailable => text("welcome.enter_gone"),
        Failure::SignedOut => text("welcome.session_over"),
        Failure::Outdated => text("server.outdated"),
        Failure::Failing | Failure::Malformed | Failure::Changed | Failure::NoRoom => {
            text("welcome.enter_failing")
        }
    }
}
