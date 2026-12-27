//! That a connection which leads nowhere does not stay open.

use std::{
    io,
    net::SocketAddr,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};

use axum::{
    extract::connect_info::Connected,
    serve::{IncomingStream, Listener},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    time::{Instant, Sleep, sleep},
};

/// Longer than any request takes, and than the time between two pings of a live
/// connection.
const PATIENCE: Duration = Duration::from_secs(75);

/// Accepts connections and ends each one that takes nothing from the server for
/// too long: one that never asks, asks letter by letter, or does not read. Also
/// one that takes a small part of an answer again and again, unless it is a
/// file.
pub struct Patient {
    listener: TcpListener,
    patience: Duration,
}

impl Patient {
    pub fn new(listener: TcpListener) -> Self {
        let patience = PATIENCE;
        Self { listener, patience }
    }
}

impl Listener for Patient {
    type Io = Watched;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Watched, SocketAddr) {
        // The one of axum goes on after an error.
        let (stream, address) = Listener::accept(&mut self.listener).await;
        (Watched::new(stream, self.patience), address)
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }
}

/// Who opened a connection.
#[derive(Clone)]
pub struct Peer {
    pub address: SocketAddr,
    is_sending: Arc<AtomicBool>,
    is_answered: Arc<AtomicBool>,
}

impl Peer {
    /// Until this is dropped, everything that goes out is one answer, which has
    /// to be taken in the time that a pause may last.
    pub fn takes_once(&self) -> TakesOnce {
        self.is_answered.store(true, Ordering::Relaxed);
        TakesOnce(self.is_answered.clone())
    }

    /// Until this is dropped, everything that comes gets the whole time once
    /// more. For a request that is so large that it takes longer. Whoever reads
    /// it has to end it if it takes too long.
    pub fn sends_much(&self) -> SendsMuch {
        self.is_sending.store(true, Ordering::Relaxed);
        SendsMuch(self.is_sending.clone())
    }
}

pub struct SendsMuch(Arc<AtomicBool>);

impl Drop for SendsMuch {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

pub struct TakesOnce(Arc<AtomicBool>);

impl Drop for TakesOnce {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

impl Connected<IncomingStream<'_, Patient>> for Peer {
    fn connect_info(stream: IncomingStream<'_, Patient>) -> Self {
        Self {
            address: *stream.remote_addr(),
            is_sending: stream.io().is_sending.clone(),
            is_answered: stream.io().is_answered.clone(),
        }
    }
}

pub struct Watched {
    stream: TcpStream,
    patience: Duration,
    end: Pin<Box<Sleep>>,
    /// Nothing came since the last answer. The first byte after it gets the
    /// whole time once more, so that a request on an old connection has it too.
    is_idle: bool,
    is_sending: Arc<AtomicBool>,
    is_answered: Arc<AtomicBool>,
    /// Some of the answer went out, so its time is running.
    has_begun: bool,
}

impl Watched {
    fn new(stream: TcpStream, patience: Duration) -> Self {
        Self {
            stream,
            patience,
            end: Box::pin(sleep(patience)),
            is_idle: true,
            is_sending: Arc::default(),
            is_answered: Arc::default(),
            has_begun: false,
        }
    }

    fn begin_anew(&mut self) {
        self.end.as_mut().reset(Instant::now() + self.patience);
    }

    fn wrote(
        &mut self,
        context: &mut Context<'_>,
        done: Poll<io::Result<usize>>,
    ) -> Poll<io::Result<usize>> {
        match done {
            Poll::Ready(Ok(_)) => {
                let is_answered = self.is_answered.load(Ordering::Relaxed);
                if !(is_answered && self.has_begun) {
                    self.begin_anew();
                } else if self.end.as_mut().poll(context).is_ready() {
                    return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
                }
                self.has_begun = is_answered;
                self.is_idle = true;
                done
            }
            Poll::Pending if self.end.as_mut().poll(context).is_ready() => {
                Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
            }
            _ => done,
        }
    }
}

impl AsyncRead for Watched {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.end.as_mut().poll(context).is_ready() {
            return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
        }
        let before = buffer.filled().len();
        let done = Pin::new(&mut self.stream).poll_read(context, buffer);
        let is_more = buffer.filled().len() > before;
        let is_new = self.is_idle && !self.is_answered.load(Ordering::Relaxed);
        if is_more && (is_new || self.is_sending.load(Ordering::Relaxed)) {
            self.is_idle = false;
            self.has_begun = false;
            self.begin_anew();
        }
        done
    }
}

impl AsyncWrite for Watched {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let done = Pin::new(&mut self.stream).poll_write(context, bytes);
        self.wrote(context, done)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        parts: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let done = Pin::new(&mut self.stream).poll_write_vectored(context, parts);
        self.wrote(context, done)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpStream as Client,
        thread,
    };

    use axum::{
        Router,
        body::Body,
        extract::ConnectInfo,
        routing::{get, post},
    };

    use super::*;

    const SHORT: Duration = Duration::from_millis(400);
    const LONG: Duration = Duration::from_secs(10);

    struct Pieces<F>(F);

    impl<F: FnMut() -> Option<Vec<u8>> + Unpin> futures_core::Stream for Pieces<F> {
        type Item = io::Result<Vec<u8>>;

        fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            Poll::Ready((self.0)().map(Ok))
        }
    }

    async fn serve() -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let patient = Patient {
            listener,
            patience: SHORT,
        };
        // More than any buffer on the way holds.
        let large = get(async || vec![b'x'; 64 * 1024 * 1024]);
        let slowly = post(async |ConnectInfo(peer): ConnectInfo<Peer>, body: Body| {
            let _sends = peer.sends_much();
            let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
            body.len().to_string()
        });
        let once = get(async |ConnectInfo(peer): ConnectInfo<Peer>| {
            let takes = peer.takes_once();
            let mut left = vec![vec![b'x'; 64 * 1024]; 1024].into_iter();
            Body::from_stream(Pieces(move || {
                let _takes = &takes;
                left.next()
            }))
        });
        let router = Router::new()
            .route("/", get(async || "here"))
            .route("/once", once)
            .route("/slowly", slowly)
            .route("/large", large)
            .into_make_service_with_connect_info::<Peer>();
        tokio::spawn(async move { axum::serve(patient, router).await });
        address
    }

    fn open(address: SocketAddr) -> Client {
        let client = Client::connect(address).unwrap();
        client.set_read_timeout(Some(LONG)).unwrap();
        client
    }

    /// Everything until the server ends the connection, which it must.
    fn rest(client: &mut Client) -> usize {
        let mut all = Vec::new();
        match client.read_to_end(&mut all) {
            Ok(_) => {}
            Err(error) => assert_eq!(error.kind(), io::ErrorKind::ConnectionReset),
        }
        all.len()
    }

    #[tokio::test]
    async fn whoever_asks_nothing_is_let_go() {
        let address = serve().await;
        let silent = tokio::task::spawn_blocking(move || rest(&mut open(address)));
        let slow = tokio::task::spawn_blocking(move || {
            let mut client = open(address);
            let began = std::time::Instant::now();
            // One more letter each time, and never the end.
            while client.write_all(b"G").is_ok() {
                assert!(began.elapsed() < LONG, "it stays open");
                thread::sleep(SHORT / 20);
            }
        });
        let deaf = tokio::task::spawn_blocking(move || {
            let mut client = open(address);
            client
                .write_all(b"GET /large HTTP/1.1\r\nhost: it\r\n\r\n")
                .unwrap();
            thread::sleep(SHORT * 3);
            assert!(rest(&mut client) < 64 * 1024 * 1024);
        });
        assert_eq!(silent.await.unwrap(), 0);
        slow.await.unwrap();
        deaf.await.unwrap();
    }

    /// How many bytes come within a long time, if a few are read again and again.
    fn sip(address: SocketAddr, path: &str) -> (usize, bool) {
        let mut client = open(address);
        let ask = format!("GET {path} HTTP/1.1\r\nhost: it\r\n\r\n");
        client.write_all(ask.as_bytes()).unwrap();
        let (mut all, mut some) = (0, vec![0; 256 * 1024]);
        let began = std::time::Instant::now();
        while began.elapsed() < SHORT * 4 {
            match client.read(&mut some) {
                Ok(0) | Err(_) => return (all, true),
                Ok(more) => all += more,
            }
            thread::sleep(SHORT / 20);
        }
        (all, false)
    }

    #[tokio::test]
    async fn an_answer_that_is_taken_once_has_one_time() {
        let address = serve().await;
        let once = tokio::task::spawn_blocking(move || sip(address, "/once"));
        let other = tokio::task::spawn_blocking(move || sip(address, "/large"));
        let (some, is_ended) = once.await.unwrap();
        assert!(is_ended && some < 64 * 1024 * 1024, "{some}");
        assert!(!other.await.unwrap().1, "a file may take its time");
    }

    #[tokio::test]
    async fn a_large_request_may_take_its_time() {
        let address = serve().await;
        let client = tokio::task::spawn_blocking(move || {
            let mut client = open(address);
            let head = b"POST /slowly HTTP/1.1\r\nhost: it\r\ncontent-length: 10\r\n\r\n";
            client.write_all(head).unwrap();
            for _ in 0..10 {
                thread::sleep(SHORT / 3);
                client.write_all(b"x").unwrap();
            }
            let mut answer = [0; 1024];
            let length = client.read(&mut answer).unwrap();
            assert!(answer[..length].ends_with(b"10"));
            // From here on it is like every other one.
            assert_eq!(rest(&mut client), 0);
        });
        client.await.unwrap();
    }

    #[tokio::test]
    async fn whoever_goes_on_asking_stays() {
        let address = serve().await;
        let client = tokio::task::spawn_blocking(move || {
            let mut client = open(address);
            for _ in 0..6 {
                client
                    .write_all(b"GET / HTTP/1.1\r\nhost: it\r\n\r\n")
                    .unwrap();
                let mut answer = [0; 1024];
                let mut length = 0;
                while !answer[..length].ends_with(b"here") {
                    let more = client.read(&mut answer[length..]).unwrap();
                    assert!(more > 0, "it was cut off");
                    length += more;
                }
                thread::sleep(SHORT / 3);
            }
        });
        client.await.unwrap();
    }
}
