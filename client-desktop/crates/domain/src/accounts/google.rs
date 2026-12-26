//! Getting in with an account of Google. The browser of the system asks, and
//! its answer proves an address just as a code does.

use std::sync::Arc;

use super::{SignInProblem, Verified};
use crate::{Workspace, invites::is_email};

/// One question to Google. A copy is the same question, a new one is another.
#[derive(Clone, Debug)]
pub struct GoogleRequest(Arc<()>);

impl PartialEq for GoogleRequest {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for GoogleRequest {}

impl GoogleRequest {
    pub fn answer(&self, reply: GoogleReply) -> GoogleAnswer {
        GoogleAnswer {
            request: self.clone(),
            reply,
        }
    }
}

/// What came back from the browser, and to which question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoogleAnswer {
    request: GoogleRequest,
    reply: GoogleReply,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GoogleReply {
    /// Google knows this person, and that the address is theirs.
    Account { email: Arc<str>, name: Arc<str> },
    /// Someone turned back in the browser.
    Cancelled,
    /// Google could not tell who it is.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoogleProblem {
    /// There is no connection.
    Offline,
    /// The server answers with an error.
    Failing,
    Cancelled,
    /// Google proved no address.
    Failed,
    /// The server takes no more of these for a while.
    TooMany {
        /// In seconds.
        wait: u32,
    },
    /// The server needs a later version of the application.
    Outdated,
    /// Nobody waits for this answer any more, so it means nothing.
    Unasked,
}

impl Workspace {
    pub fn request_google(&self) -> Result<GoogleRequest, GoogleProblem> {
        self.reach_google()?;
        Ok(GoogleRequest(Arc::new(())))
    }

    /// Takes an answer only for the question that someone still waits for.
    pub fn check_google(
        &self,
        waiting: Option<&GoogleRequest>,
        answer: &GoogleAnswer,
    ) -> Result<Verified, GoogleProblem> {
        if waiting != Some(&answer.request) {
            return Err(GoogleProblem::Unasked);
        }
        let (email, name) = match &answer.reply {
            GoogleReply::Account { email, name } => {
                let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
                (email.trim().to_lowercase(), name)
            }
            GoogleReply::Cancelled => return Err(GoogleProblem::Cancelled),
            GoogleReply::Failed => return Err(GoogleProblem::Failed),
        };
        self.reach_google()?;
        if !is_email(&email) {
            return Err(GoogleProblem::Failed);
        }
        Ok(Verified {
            email: email.into(),
            name: (!name.is_empty()).then(|| name.into()),
        })
    }

    fn reach_google(&self) -> Result<(), GoogleProblem> {
        self.reach_server().map_err(|problem| match problem {
            SignInProblem::Offline => GoogleProblem::Offline,
            _ => GoogleProblem::Failing,
        })
    }
}
