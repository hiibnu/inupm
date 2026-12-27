//! What the program does for whoever runs the server, beside serving:
//! `docs/ARCHITECTURE.md`, from section 65 on.

use std::{
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor, message::header::ContentType,
};
use tokio::time::timeout;

use crate::{Error, MIGRATOR, Result, config::Notices};

/// Longer than a healthy server takes to ask its database.
const ASKING: Duration = Duration::from_secs(4);
/// For one mail, from connecting to the last answer.
const SENDING: Duration = Duration::from_secs(20);

/// Whether the server that listens here can answer.
pub async fn healthy(listen: SocketAddr) -> Result<()> {
    let silent = Error::Busy("it does not answer as a healthy server does");
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(ASKING)
        .build();
    let request = match client {
        Ok(client) => client.get(format!("http://{}/healthz", nearest(listen))),
        Err(_) => return Err(Error::Bug("nothing can be asked")),
    };
    match request.send().await {
        Ok(answer) if answer.status().is_success() => Ok(()),
        Ok(_) | Err(_) => Err(silent),
    }
}

/// Whoever listens everywhere is asked on this computer.
fn nearest(mut listen: SocketAddr) -> SocketAddr {
    if listen.ip().is_unspecified() {
        listen.set_ip(match listen {
            SocketAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
            SocketAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
        });
    }
    listen
}

/// The number of the newest migration that this program knows. A database with
/// a higher one belongs to a newer program.
pub fn schema() -> i64 {
    MIGRATOR.iter().map(|it| it.version).max().unwrap_or(0)
}

/// Writes to whoever runs the server. The first line is the subject.
pub async fn notify(notices: Notices, text: &str) -> Result<()> {
    let number = u128::from(getrandom::u64()?) << 64 | u128::from(getrandom::u64()?);
    let host = notices.from.email.domain().to_owned();
    let (subject, body) = text.split_once('\n').unwrap_or((text, ""));
    let message = Message::builder()
        .from(notices.from)
        .to(notices.to)
        .message_id(Some(format!("<{number:032x}@{host}>")))
        .subject(subject)
        .header(ContentType::TEXT_PLAIN)
        .body(body.trim_start().to_owned())
        .map_err(|_| Error::Mail("it cannot be written"))?;
    let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(&notices.smtp_url)
        .map_err(|_| Error::Mail("the address of the mail server makes no sense"))?
        .timeout(Some(SENDING))
        .build();
    // A mail server repeats addresses in its answers, so none is told.
    match timeout(SENDING, transport.send(message)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) if error.is_permanent() => Err(Error::Mail("it was refused")),
        Ok(Err(_)) | Err(_) => Err(Error::Mail("the mail server does not take it now")),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    use super::*;

    /// A server that gives everyone the same answer.
    fn answering(status: &'static str) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _asked = stream.read(&mut [0; 1024]).unwrap();
            let answer = format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\n\r\n");
            stream.write_all(answer.as_bytes()).unwrap();
        });
        address
    }

    #[tokio::test]
    async fn only_a_server_that_can_work_is_healthy() {
        let everywhere = |it: SocketAddr| SocketAddr::from(([0, 0, 0, 0], it.port()));
        assert!(
            healthy(everywhere(answering("204 No Content")))
                .await
                .is_ok()
        );
        let sick = answering("503 Service Unavailable");
        assert!(healthy(sick).await.is_err());
        // Nobody listens there any more.
        let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
        assert!(healthy(gone.unwrap()).await.is_err());
    }

    #[test]
    fn the_newest_migration_is_known() {
        assert!(schema() >= 5);
    }
}
