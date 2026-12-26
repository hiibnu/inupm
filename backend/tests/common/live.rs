//! One end of an open connection.

use std::{
    io::{ErrorKind, Write},
    net::TcpStream,
    thread::{self, JoinHandle},
};

use inupm_protocol::{
    ClientFrame, Delivery, Epoch, GoodbyeReason, Hello, Load, PROTOCOL, Seq, ServerFrame, http,
};
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};
use tungstenite::{Message, client::IntoClientRequest, protocol::WebSocketConfig};

use super::{PATIENCE, Person};

/// An open connection. It reads in a thread, because the client of the desktop
/// application blocks as well.
pub struct Live {
    pub frames: mpsc::Receiver<String>,
    stream: Option<TcpStream>,
    thread: Option<JoinHandle<()>>,
    /// Everything that ever arrived, as it was written.
    pub heard: String,
    /// What came without a number and was not looked at.
    pub passing: Vec<ServerFrame>,
    requests: u32,
}

impl Live {
    pub async fn open(person: &Person, epoch: Epoch, cursor: Seq) -> Self {
        let start = ClientFrame::Start {
            protocol: PROTOCOL,
            epoch,
            cursor,
        };
        Self::open_with(person, serde_json::to_string(&start).unwrap()).await
    }

    pub async fn open_with(person: &Person, start: String) -> Self {
        let (go, wait) = std::sync::mpsc::channel();
        go.send(()).unwrap();
        Self::open_after(person, start, wait).await
    }

    /// Is connected at once, but says its first word only when told to.
    pub async fn open_after(
        person: &Person,
        start: String,
        wait: std::sync::mpsc::Receiver<()>,
    ) -> Self {
        let url = format!("ws://{}{}", person.address, http::live(person.workspace));
        let mut request = url.into_client_request().unwrap();
        let headers = request.headers_mut();
        let bearer = format!("Bearer {}", person.token);
        headers.insert("authorization", bearer.parse().unwrap());
        headers.insert(http::PROTOCOL_HEADER, PROTOCOL.into());
        let address = person.address;
        let (opened, is_open) = oneshot::channel();
        let (sender, frames) = mpsc::channel(4);
        // What the contract asks of an application.
        let config = WebSocketConfig::default()
            .max_message_size(Some(64 << 20))
            .max_frame_size(Some(64 << 20));
        let thread = thread::spawn(move || {
            let stream = TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(PATIENCE * 3)).unwrap();
            let kept = stream.try_clone().unwrap();
            let (mut socket, _) =
                tungstenite::client::client_with_config(request, stream, Some(config)).unwrap();
            opened.send(kept).unwrap();
            if wait.recv().is_err() {
                return;
            }
            socket.send(Message::text(start)).unwrap();
            loop {
                match socket.read() {
                    Ok(Message::Text(text)) => {
                        if sender.blocking_send(text.to_string()).is_err() {
                            return;
                        }
                    }
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(error))
                        if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                    {
                        return;
                    }
                    Err(_) => return,
                }
            }
        });
        let stream = timeout(PATIENCE, is_open).await.unwrap().unwrap();
        Self {
            frames,
            stream: Some(stream),
            thread: Some(thread),
            heard: String::new(),
            passing: Vec::new(),
            requests: 0,
        }
    }

    /// Bytes that no real application would send.
    pub fn write(&mut self, bytes: &[u8]) {
        self.stream.as_mut().unwrap().write_all(bytes).unwrap();
    }

    /// Says something in the middle of a conversation. A mask of zeros is a mask.
    pub fn say(&mut self, frame: &ClientFrame) {
        let text = serde_json::to_string(frame).unwrap();
        let mut bytes = vec![0x81];
        if let Ok(short @ 0..126) = u8::try_from(text.len()) {
            bytes.push(0x80 | short);
        } else {
            bytes.push(0xfe);
            bytes.extend(u16::try_from(text.len()).unwrap().to_be_bytes());
        }
        bytes.extend([0; 4]);
        bytes.extend(text.as_bytes());
        self.write(&bytes);
    }

    /// Returns the number of the request.
    pub fn ask(&mut self, load: Load) -> u32 {
        self.requests += 1;
        let request = self.requests;
        self.say(&ClientFrame::Load { request, load });
        request
    }

    /// The next frame that must not be lost.
    pub async fn numbered(&mut self) -> Option<ServerFrame> {
        loop {
            match self.frame().await {
                Some(it @ (ServerFrame::Typing { .. } | ServerFrame::Presence { .. })) => {
                    self.passing.push(it);
                }
                other => return other,
            }
        }
    }

    /// `None` once the server closed.
    pub async fn frame(&mut self) -> Option<ServerFrame> {
        let frame = timeout(PATIENCE, self.frames.recv()).await;
        let frame = frame.expect("a frame in time")?;
        self.heard.push_str(&frame);
        Some(serde_json::from_str(&frame).unwrap())
    }

    pub async fn hello(&mut self) -> Hello {
        match self.numbered().await {
            Some(ServerFrame::Hello(hello)) => hello,
            other => panic!("not a hello: {other:?}"),
        }
    }

    pub async fn delivery(&mut self) -> Delivery {
        match self.numbered().await {
            Some(ServerFrame::Delivery(delivery)) => delivery,
            other => panic!("not a delivery: {other:?}"),
        }
    }

    pub async fn goodbye(&mut self) -> GoodbyeReason {
        match self.numbered().await {
            Some(ServerFrame::Goodbye { reason }) => reason,
            other => panic!("not a goodbye: {other:?}"),
        }
    }

    pub async fn is_closed(&mut self) -> bool {
        self.numbered().await.is_none()
    }
}

/// Cuts the cable: the server is not told.
impl Drop for Live {
    fn drop(&mut self) {
        self.frames.close();
        if let Some(stream) = self.stream.take() {
            // The server may have closed it already.
            stream.shutdown(std::net::Shutdown::Both).ok();
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
            && !thread::panicking()
        {
            panic!("the reader broke");
        }
    }
}
