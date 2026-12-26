//! How someone proves who they are, and what their session opens. The requests
//! here need no session, only [`PROTOCOL_HEADER`](crate::http::PROTOCOL_HEADER).
//!
//! Whether an address is known is never told: signing in and making an account
//! are the same steps with the same answers.

use serde::{Deserialize, Serialize};

use crate::{ReturnTag, Secret, SessionInfo};

/// `GET`, answered with [`Ways`].
pub const WAYS: &str = "/v1/sign-in";
/// `POST` with [`CodeRequest`], answered with [`CodeSent`].
pub const CODE: &str = "/v1/sign-in/code";
/// `POST` with [`CodeCheck`], answered with [`CodeOutcome`].
pub const CODE_CHECK: &str = "/v1/sign-in/code/check";
/// `POST` with [`GoogleStart`], answered with [`GoogleStarted`].
pub const GOOGLE: &str = "/v1/sign-in/google";
/// `POST` with [`GoogleFinish`], answered with [`GoogleOutcome`].
pub const GOOGLE_FINISH: &str = "/v1/sign-in/google/finish";
/// `POST` with the session and an empty body, answered with
/// [`Done`](crate::Done). 401 means that the session had ended already.
pub const SIGN_OUT: &str = "/v1/sign-out";

/// Digits of a code.
pub const CODE_DIGITS: usize = 6;
/// Wrong tries that one attempt allows, also over several codes.
pub const CODE_TRIES: u8 = 5;
/// How long one code counts.
pub const CODE_SECONDS: u32 = 10 * 60;
/// Until another code may be asked for in the same attempt.
pub const RESEND_SECONDS: u32 = 30;
/// How long someone may take in the browser.
pub const GOOGLE_SECONDS: u32 = 10 * 60;

/// What a server offers besides a code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ways {
    #[serde(default)]
    pub google: bool,
}

/// The language of the application, for what the server mails.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Id,
    En,
    /// Counts as English.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeRequest {
    pub email: String,
    pub language: Language,
    /// Set to get another code in the same attempt. Its wrong tries go on
    /// counting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<Secret>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeSent {
    /// Without it the code is worth nothing. The mail does not hold it.
    pub attempt: Secret,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeCheck {
    pub attempt: Secret,
    /// The same as in [`CodeRequest`]. The server kept only a keyed hash of it.
    pub email: String,
    pub code: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum CodeOutcome {
    SignedIn(SignedIn),
    Wrong {
        /// How many more tries there are, at least one.
        left: u8,
    },
    /// The code is too old, or the attempt is not known.
    Expired,
    /// Too many wrong tries, or a code that was used already.
    Void,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedIn {
    /// Opens the session. Told once and never again.
    pub token: Secret,
    pub session: SessionInfo,
}

/// The application listens on a port of this computer and waits for the
/// browser.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleStart {
    /// On 127.0.0.1, from 1024 on. Never an address: the server builds that.
    pub port: u16,
    pub tag: ReturnTag,
    /// Made by the application and never given to the browser. Without it the
    /// code that comes back through the browser is worth nothing.
    pub verifier: Secret,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleStarted {
    /// What to open in the browser.
    pub url: String,
}

/// The path that the browser comes back to on the port of the application. The
/// query is `code=` with a [`Secret`], or `problem=` with a
/// [`GoogleReturnProblem`].
pub fn google_return(tag: ReturnTag) -> String {
    format!("/google/{tag}")
}

/// Why the browser came back without a code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoogleReturnProblem {
    Cancelled,
    /// Google gave no usable answer, or the server does not accept it.
    #[serde(other)]
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleFinish {
    pub code: Secret,
    pub verifier: Secret,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum GoogleOutcome {
    SignedIn(SignedIn),
    /// Wrong, too old, or used already. Which one is not told.
    #[serde(other)]
    Failed,
}

/// Never shows the code.
impl std::fmt::Debug for CodeCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeCheck").finish_non_exhaustive()
    }
}
