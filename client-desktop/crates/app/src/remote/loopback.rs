//! Sends the browser off, and waits on this computer for the one answer that it
//! brings back. Anything else that finds the port gets nothing, and uses
//! nothing up.

use std::{
    io::{self, Read as _, Write as _},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use gpui_kit::App;
use inupm_protocol::{GoogleReturnProblem, ReturnTag, Secret, sign_in::google_return};

use super::ask::apart;
use crate::store;

/// Says who plays the browser. Only for `backend/scripts/accounts.py`.
const BROWSER: &str = "INUPM_BROWSER";
/// Where that script finds the address.
const ADDRESS: &str = "browser-address";

/// For one connection, from its start to the end of what it asks.
const PATIENCE: Duration = Duration::from_secs(5);
/// In bytes, of what one connection may ask.
const LONGEST: usize = 8 * 1024;
/// Connections that may be open at once. The oldest has to go for one more.
const CALLERS: usize = 16;
/// How long nobody notices that the wait is over.
const PAUSE: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Returned {
    Code(Secret),
    Problem(GoogleReturnProblem),
}

/// Opens an address in the browser of the person. With `INUPM_BROWSER=file` a
/// debug build leaves it in its data folder instead, and never opens one.
pub fn browse(url: &str, cx: &App) -> io::Result<()> {
    let is_played = std::env::var(BROWSER).is_ok_and(|it| it == "file");
    if cfg!(not(debug_assertions)) || !is_played {
        cx.open_url(url);
        return Ok(());
    }
    let folder = store::folder_in_use(cx).ok_or(io::ErrorKind::NotFound)?;
    store::write_private(&folder.join(ADDRESS), url.as_bytes())
}

/// The open port. It closes with this.
pub struct Loopback {
    listener: TcpListener,
    port: u16,
}

/// Ends the thread that waits.
pub struct Closes(Arc<AtomicBool>);

impl Drop for Closes {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl Loopback {
    pub fn open() -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Self { listener, port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Waits for the answer with this tag. `page` is what the browser shows
    /// then. `None` after `limit`, or if there is no thread.
    pub fn wait(
        self,
        tag: ReturnTag,
        limit: Duration,
        page: String,
    ) -> (Closes, impl Future<Output = Option<Returned>> + use<>) {
        let is_over = Arc::new(AtomicBool::new(false));
        let closes = Closes(is_over.clone());
        let waiting = apart("browser answer", move || {
            let (path, end) = (google_return(tag), Instant::now() + limit);
            let mut callers = Vec::new();
            while !is_over.load(Ordering::Acquire) && Instant::now() < end {
                // An error means that nobody else is there just now.
                let new = std::iter::from_fn(|| self.listener.accept().ok());
                for (stream, _) in new.take(CALLERS) {
                    if callers.len() == CALLERS {
                        callers.remove(0);
                    }
                    callers.extend(Caller::new(stream));
                }
                let mut ix = 0;
                while let Some(caller) = callers.get_mut(ix) {
                    match caller.hear() {
                        Heard::Part => ix += 1,
                        Heard::Nothing => drop(callers.remove(ix)),
                        Heard::All => {
                            let caller = callers.remove(ix);
                            // An error means that this one asked for nothing.
                            if let Ok(Some(returned)) = caller.answer(&path, &page) {
                                return Some(returned);
                            }
                        }
                    }
                }
                thread::sleep(PAUSE);
            }
            None
        });
        (closes, async move { waiting.await.flatten() })
    }
}

/// One connection. None of them ever keeps the others waiting.
struct Caller {
    stream: TcpStream,
    asked: Vec<u8>,
    end: Instant,
}

enum Heard {
    /// The first line and the headers.
    All,
    Part,
    /// It is gone, says too much, or takes too long.
    Nothing,
}

impl Caller {
    fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            asked: Vec::new(),
            end: Instant::now() + PATIENCE,
        })
    }

    fn hear(&mut self) -> Heard {
        let mut piece = [0; 1024];
        while self.asked.len() < LONGEST {
            match self.stream.read(&mut piece) {
                Ok(0) => return Heard::Nothing,
                Ok(count) => self.asked.extend_from_slice(&piece[..count]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    return if Instant::now() < self.end {
                        Heard::Part
                    } else {
                        Heard::Nothing
                    };
                }
                Err(_) => return Heard::Nothing,
            }
            if self.asked.windows(4).any(|it| it == b"\r\n\r\n") {
                return Heard::All;
            }
        }
        Heard::Nothing
    }

    fn answer(mut self, path: &str, page: &str) -> io::Result<Option<Returned>> {
        let returned = target(&self.asked).and_then(|target| read(target, path));
        let (status, body) = match returned {
            Some(_) => ("200 OK", page),
            None => ("404 Not Found", ""),
        };
        let sent = self.send(status, body);
        // The answer counts even if the browser never shows the page.
        if returned.is_none() {
            sent?;
        }
        Ok(returned)
    }

    fn send(&mut self, status: &str, body: &str) -> io::Result<()> {
        self.stream.set_nonblocking(false)?;
        self.stream.set_write_timeout(Some(PATIENCE))?;
        write!(
            self.stream,
            "HTTP/1.1 {status}\r\n\
             Content-Type: text/html; charset=utf-8\r\n\
             Content-Length: {}\r\n\
             Cache-Control: no-store\r\n\
             Referrer-Policy: no-referrer\r\n\
             Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n\
             Connection: close\r\n\r\n{body}",
            body.len(),
        )
    }
}

fn target(asked: &[u8]) -> Option<&str> {
    let line = asked.split(|it| *it == b'\r').next()?;
    let mut words = str::from_utf8(line).ok()?.split(' ');
    let is_get = words.next() == Some("GET");
    let target = words.next().filter(|_| is_get)?;
    words.next().filter(|it| it.starts_with("HTTP/1."))?;
    Some(target)
}

/// Exactly the path that nobody else knows, and exactly one answer.
fn read(target: &str, path: &str) -> Option<Returned> {
    let (asked, query) = target.split_once('?')?;
    let (name, value) = query.split_once('=').filter(|_| asked == path)?;
    match (name, value) {
        ("code", code) => code.to_owned().try_into().ok().map(Returned::Code),
        ("problem", "cancelled") => Some(Returned::Problem(GoogleReturnProblem::Cancelled)),
        ("problem", "failed") => Some(Returned::Problem(GoogleReturnProblem::Failed)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        pin::pin,
        task::{Context, Poll, Waker},
    };

    const TAG: ReturnTag = ReturnTag::from_bytes([3; 16]);

    fn ask(port: u16, line: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("it listens");
        write!(stream, "{line} HTTP/1.1\r\nHost: x\r\n\r\n").expect("it reads");
        let mut answer = String::new();
        // It may close before everything was read, which is fine for a 404.
        _ = stream.read_to_string(&mut answer);
        answer
    }

    fn settle<T>(future: impl Future<Output = T>) -> T {
        let mut future = pin!(future);
        loop {
            let polled = future
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()));
            if let Poll::Ready(it) = polled {
                return it;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn only_the_exact_path_brings_an_answer_and_only_once() {
        let open = Loopback::open().expect("a port");
        let port = open.port();
        let minute = Duration::from_mins(1);
        let (_closes, waiting) = open.wait(TAG, minute, "<p>Kembali</p>".into());
        let (path, code) = (google_return(TAG), "ab".repeat(32));
        let other = google_return(ReturnTag::from_bytes([4; 16]));
        for wrong in [
            format!("GET {other}?code={code}"),
            format!("GET {path}?code={code}&state=1"),
            format!("GET {path}?code=12"),
            format!("GET {path}/?code={code}"),
            format!("GET {path}"),
            format!("POST {path}?code={code}"),
            "GET /favicon.ico".into(),
        ] {
            assert!(ask(port, &wrong).starts_with("HTTP/1.1 404"), "{wrong}");
        }
        let page = ask(port, &format!("GET {path}?code={code}"));
        assert!(page.contains("no-store") && page.ends_with("<p>Kembali</p>"));
        assert_eq!(
            settle(waiting),
            Some(Returned::Code(Secret::from_bytes([0xab; 32])))
        );
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
    }

    #[test]
    fn whoever_connects_and_says_nothing_keeps_nobody_waiting() {
        let open = Loopback::open().expect("a port");
        let port = open.port();
        let (_closes, waiting) = open.wait(TAG, Duration::from_mins(1), String::new());
        // As a browser does that connects ahead, or a program that wants to
        // hold the port.
        let silent = || TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("it listens");
        let _silent: Vec<_> = (0..CALLERS * 2).map(|_| silent()).collect();
        let begin = Instant::now();
        let (path, code) = (google_return(TAG), "ab".repeat(32));
        assert!(ask(port, &format!("GET {path}?code={code}")).starts_with("HTTP/1.1 200"));
        assert!(settle(waiting).is_some() && begin.elapsed() < PATIENCE / 2);
    }

    #[test]
    fn the_port_closes_after_the_limit_and_when_nobody_waits() {
        let open = Loopback::open().expect("a port");
        let port = open.port();
        let (_closes, waiting) = open.wait(TAG, Duration::from_millis(80), String::new());
        assert_eq!(settle(waiting), None);
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());

        let open = Loopback::open().expect("a port");
        let port = open.port();
        let (closes, waiting) = open.wait(TAG, Duration::from_mins(1), String::new());
        drop(closes);
        assert_eq!(settle(waiting), None);
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
    }
}
