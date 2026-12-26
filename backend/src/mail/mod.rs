//! Mails: plain text, one person each.

mod words;

use std::time::Duration;

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{Mailbox, header::ContentType},
};
use tokio::time::timeout;

use crate::{Error, Result};

pub use words::{code, invitation};

/// For one mail, from connecting to the last answer.
const SENDING: Duration = Duration::from_secs(10);

pub struct Mail {
    subject: &'static str,
    body: String,
}

/// Knows the way to the mail server. It has no `Debug`, because it holds a
/// password.
pub struct Mailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
}

impl Mailer {
    /// `None` if one of them cannot be read.
    pub fn new(url: &str, from: &str) -> Option<Self> {
        let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(url).ok()?;
        Some(Self {
            transport: transport.timeout(Some(SENDING)).build(),
            from: from.parse().ok()?,
        })
    }

    /// Must not be called with a connection to the database in hand.
    pub async fn send(&self, to: &str, mail: Mail) -> Result<()> {
        let to = to.parse().map_err(|_| Error::Mail("no such address"))?;
        let number = u128::from(getrandom::u64()?) << 64 | u128::from(getrandom::u64()?);
        let host = self.from.email.domain();
        let message = Message::builder()
            .from(self.from.clone())
            .to(Mailbox::new(None, to))
            .message_id(Some(format!("<{number:032x}@{host}>")))
            .subject(mail.subject)
            .header(ContentType::TEXT_PLAIN)
            .body(mail.body)
            .map_err(|_| Error::Mail("it cannot be written"))?;
        // A mail server repeats the address in its answers, so only the kind of
        // an error is told.
        match timeout(SENDING, self.transport.send(message)).await {
            Err(_) => Err(Error::Mail("it took too long")),
            Ok(Err(error)) if error.is_permanent() => Err(Error::Mail("it was refused")),
            Ok(Err(error)) if error.is_transient() => Err(Error::Mail("it was put off")),
            Ok(Err(error)) if error.is_timeout() => Err(Error::Mail("it took too long")),
            Ok(Err(_)) => Err(Error::Mail("the mail server cannot be reached")),
            Ok(Ok(_)) => Ok(()),
        }
    }
}
