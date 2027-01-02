//! Only one copy of the application works in a folder. Another one that is started
//! brings the window of the first one forward and ends. The first one writes down where
//! it listens, for nobody but this person, so that no other program can do the same.

use std::{
    io::{self, Read as _, Write as _},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use gpui_kit::App;

use crate::{
    APP_NAME,
    remote::{Sender, mailbox, random_secret},
    show_main,
    store::{self, Lock, RUNNING},
};

/// What follows the secret: whether the window comes forward.
const SHOW: u8 = b'+';
const STAY: u8 = b'-';
const HEARD: [u8; 2] = *b"ok";
/// For each step of one connection.
const PATIENCE: Duration = Duration::from_secs(1);
/// After someone who is no copy of the application, and before the next try.
const PAUSE: Duration = Duration::from_millis(100);
/// How long another copy may take until it listens, or to end.
const STARTS: Duration = Duration::from_secs(5);

/// Takes the folder. `None` if another copy has it and goes on instead of this one. If
/// that one never listens, this one opens and says that it saves nothing.
pub fn take(folder: &Path, is_behind: bool) -> Option<Lock> {
    let end = Instant::now() + STARTS;
    loop {
        let lock = Lock::take(folder);
        if !matches!(lock, Lock::Taken) {
            return Some(lock);
        }
        // An error means that it is still starting, or ending.
        if tell(folder, is_behind).is_ok() {
            return None;
        }
        if Instant::now() >= end {
            return Some(lock);
        }
        thread::sleep(PAUSE);
    }
}

fn tell(folder: &Path, is_behind: bool) -> io::Result<()> {
    let broken = || io::Error::from(io::ErrorKind::InvalidData);
    let said = store::read_private(&folder.join(RUNNING))?.ok_or(io::ErrorKind::NotFound)?;
    let said = String::from_utf8(said).map_err(|_| broken())?;
    let (port, secret) = said.split_once(' ').ok_or_else(broken)?;
    let port: u16 = port.parse().map_err(|_| broken())?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, PATIENCE)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut words = secret.as_bytes().to_vec();
    words.push(if is_behind { STAY } else { SHOW });
    stream.write_all(&words)?;
    let mut heard = [0; HEARD.len()];
    stream.read_exact(&mut heard)?;
    if heard == HEARD {
        Ok(())
    } else {
        Err(broken())
    }
}

/// Listens to copies that are started later. Without it they open beside this one.
pub fn listen(cx: &mut App) {
    let Some(folder) = store::folder_in_use(cx).filter(|_| !store::is_busy(cx)) else {
        return;
    };
    let (wishes, mut heard) = mailbox(1);
    let opened = open(folder).and_then(|(listener, secret)| {
        let waiting = thread::Builder::new().name("other copies".into());
        waiting.spawn(move || wait(&listener, &secret, &wishes))
    });
    if let Err(error) = opened {
        eprintln!("{APP_NAME}: a second start will not find this one: {error}");
        return;
    }
    cx.spawn(async move |cx| {
        while heard.next().await.is_some() {
            cx.update(show_main);
        }
    })
    .detach();
}

fn open(folder: &Path) -> io::Result<(TcpListener, String)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    let secret = random_secret().ok_or_else(|| io::Error::other("no random bytes"))?;
    let secret = secret.reveal();
    store::write_private(&folder.join(RUNNING), format!("{port} {secret}").as_bytes())?;
    Ok((listener, secret))
}

/// Sleeps until someone connects, as long as anyone wants to know.
fn wait(listener: &TcpListener, secret: &str, wishes: &Sender<()>) {
    for stream in listener.incoming() {
        match stream.and_then(|stream| hear(stream, secret)) {
            Ok(true) if !wishes.send(()) => return,
            Ok(_) => {}
            Err(_) => thread::sleep(PAUSE),
        }
    }
}

/// Whether the window comes forward.
fn hear(mut stream: TcpStream, secret: &str) -> io::Result<bool> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut words = vec![0; secret.len() + 1];
    stream.read_exact(&mut words)?;
    let is_shown = match words.split_last() {
        Some((&SHOW, said)) if said == secret.as_bytes() => true,
        Some((&STAY, said)) if said == secret.as_bytes() => false,
        _ => return Err(io::ErrorKind::PermissionDenied.into()),
    };
    stream.write_all(&HEARD)?;
    Ok(is_shown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process};

    #[test]
    fn a_later_copy_is_heard_and_a_stranger_is_not() {
        let folder = env::temp_dir().join(format!("inupm-one-{}", process::id()));
        fs::create_dir_all(&folder).expect("a folder");
        assert!(tell(&folder, false).is_err());

        let (listener, secret) = open(&folder).expect("a port");
        let port = listener.local_addr().expect("its address").port();
        let hearing = thread::spawn(move || {
            [(); 3].map(|()| {
                let (stream, _) = listener.accept().expect("someone");
                hear(stream, &secret).ok()
            })
        });
        let held = Lock::take(&folder);
        assert!(matches!(held, Lock::Mine(_)));
        assert!(take(&folder, false).is_none());
        tell(&folder, true).expect("it listens");
        let wrong = format!("{port} {}", "0".repeat(64));
        fs::write(folder.join(RUNNING), wrong).expect("writable");
        assert!(tell(&folder, false).is_err());
        let heard = hearing.join().expect("it ends");
        assert_eq!(heard, [Some(true), Some(false), None]);
        // The first one ends while another one waits for it.
        let ending = thread::spawn(move || {
            thread::sleep(PAUSE);
            drop(held);
        });
        assert!(matches!(take(&folder, false), Some(Lock::Mine(_))));
        ending.join().expect("it ends");
        fs::remove_dir_all(&folder).expect("it is there");
    }
}
