//! What goes over the wire: one answer for each request, and the open
//! connection.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::channel,
    },
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use tungstenite::{Message, WebSocket, handshake::derive_accept_key, protocol::Role};

use super::{Live, World, epoch, lock, storage::Raw};

pub(super) fn serve(
    stream: TcpStream,
    world: &Arc<Mutex<World>>,
    is_over: &AtomicBool,
) -> std::io::Result<()> {
    if lock(world).is_down {
        return Ok(());
    }
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut words = line.split_whitespace();
    let (Some(method), Some(path)) = (words.next(), words.next()) else {
        return Ok(());
    };
    let asked = format!("{method} {path}");
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let Some((name, value)) = line.trim_end().split_once(": ") else {
            break;
        };
        headers.insert(name.to_ascii_lowercase(), value.to_owned());
    }
    let length = headers.get("content-length").and_then(|it| it.parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    reader.read_exact(&mut body)?;
    let session = headers.get("authorization").map_or("", String::as_str);
    let session = session.trim_start_matches("Bearer ").to_owned();
    assert_eq!(headers.get("inupm-protocol").map(String::as_str), Some("2"));

    if let Some(key) = headers.get("sec-websocket-key") {
        return follow(stream, world, &asked, session, key);
    }
    let answer = {
        let mut world = lock(world);
        world.log.push(asked.clone());
        let raw = world.answer_raw(&asked, &session, &headers, &body);
        raw.unwrap_or_else(|| {
            let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
            Raw::Json(world.answer(&asked, &session, &body))
        })
    };
    while lock(world).held.contains(&asked) && !is_over.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(2));
    }
    let mut stream = stream;
    let (status, answer) = match answer {
        Raw::Json(answer) => answer,
        Raw::Cut => return Ok(()),
        Raw::Bytes {
            status,
            length,
            bytes,
        } => {
            write!(
                stream,
                "HTTP/1.1 {status} Answer\r\ncontent-type: application/octet-stream\r\n\
                 content-length: {length}\r\nconnection: close\r\n\r\n"
            )?;
            return stream.write_all(&bytes);
        }
    };
    let answer = answer.to_string();
    write!(
        stream,
        "HTTP/1.1 {status} Answer\r\ncontent-type: application/json\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n{answer}",
        answer.len()
    )
}

/// The open connection: a greeting, what was missed, and then the news.
fn follow(
    mut stream: TcpStream,
    world: &Arc<Mutex<World>>,
    asked: &str,
    session: String,
    key: &str,
) -> std::io::Result<()> {
    let id = asked
        .split('/')
        .nth(3)
        .and_then(|it| it.parse::<u64>().ok());
    let id = id.expect("a workspace");
    let me = {
        let world = lock(world);
        let email = world.sessions.get(&session);
        email.map(|it| world.active_in(id, it))
    };
    let me = match me {
        Some(Some(me)) => me,
        other => {
            let (status, error) = match other {
                None => (401, "signed_out"),
                Some(_) => (404, "unavailable"),
            };
            let body = json!({ "error": error }).to_string();
            return write!(
                stream,
                "HTTP/1.1 {status} No\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    };
    write!(
        stream,
        "HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: upgrade\r\n\
         sec-websocket-accept: {}\r\n\r\n",
        derive_accept_key(key.as_bytes())
    )?;
    let mut socket = WebSocket::from_raw_socket(stream.try_clone()?, Role::Server, None);
    let Ok(Message::Text(start)) = socket.read() else {
        return Ok(());
    };
    let start: Value = serde_json::from_str(&start)?;
    let cursor = start["cursor"].as_u64().expect("a number");
    let (news, heard) = channel();
    {
        let mut world = lock(world);
        let company = &world.companies[&id];
        let hello = json!({ "frame": "hello", "protocol": 1, "epoch": epoch(id),
            "seq": company.seq, "me": me, "capabilities": world.capabilities(),
            "resume": "continue" });
        _ = news.send(hello);
        if world.is_talking {
            _ = news.send(json!({ "frame": "presence", "is_whole": true,
                "came": world.online }));
        }
        for (from, event) in &company.events {
            if *from >= cursor {
                _ = news.send(event.clone());
            }
        }
        world.lives.push(Live {
            workspace: id,
            session,
            news: news.clone(),
            socket: stream.try_clone()?,
        });
    }
    let shared = world.clone();
    thread::spawn(move || {
        let mut said = WebSocket::from_raw_socket(stream, Role::Server, None);
        while let Ok(Message::Text(frame)) = said.read() {
            let frame = serde_json::from_str(&frame).expect("a frame");
            lock(&shared).listen(id, &frame, &news);
        }
    });
    for frame in heard {
        let is_last = frame["frame"] == "goodbye";
        if socket.send(Message::text(frame.to_string())).is_err() || is_last {
            break;
        }
    }
    Ok(())
}
