//! Sessions against a real LiveKit. `scripts/livekit.py` starts one and runs them.
//! They print what they measured.

use std::{
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures_util::StreamExt as _;
use inupm_protocol::{
    Call, CallPass, CallSeat, CallState, ContentId, ConversationId, MemberId, MessageId, Timestamp,
};
use livekit::{
    Room, RoomEvent, RoomOptions,
    prelude::{RemoteAudioTrack, RemoteTrack},
    webrtc::{audio_stream::native::NativeAudioStream, stats::RtcStats},
};
use tokio::time::{sleep, timeout};

use crate::{
    DeviceChoice, End, Fact, Facts, Frame, Line, Media, Person, Reaction, Session, Source,
    SourceKind, Tile, TileKind, Trouble,
    made::{ROUND_MS, now_ms},
};

const NEEDS: &str = "scripts/livekit.py runs this";

fn helper(words: &[&str]) -> String {
    let script = std::env::var("INUPM_LIVEKIT_HELPER").expect(NEEDS);
    let output = Command::new(script).args(words).output().expect(NEEDS);
    assert!(output.status.success(), "{words:?}");
    String::from_utf8(output.stdout).expect("text")
}

fn url() -> String {
    let port = std::env::var("INUPM_LIVEKIT_PORT").expect(NEEDS);
    format!("ws://127.0.0.1:{port}")
}

fn seat(member: u64) -> CallSeat {
    CallSeat {
        member: MemberId::new(member).expect("an ID"),
        stay: ContentId::new(70 + member).expect("an ID"),
    }
}

fn pass(room: &str, member: u64) -> CallPass {
    CallPass {
        url: url(),
        token: helper(&["--token", room, &seat(member).to_string()]),
        ..plain_pass(member)
    }
}

fn plain_pass(member: u64) -> CallPass {
    let seat = seat(member);
    CallPass {
        call: Call {
            id: MessageId::new(9).expect("an ID"),
            conversation: ConversationId::new(5).expect("an ID"),
            by: seat.member,
            meeting: None,
            state: CallState::Running,
            started: Timestamp::from_unix_millis(0),
            ended: None,
            people: vec![seat.member],
            guests: vec![seat.member],
        },
        seat,
        url: String::new(),
        token: String::new(),
    }
}

/// One application: what it was told so far, kept up to date by a task.
struct App {
    session: Session,
    told: Arc<Mutex<Vec<(Instant, Fact)>>>,
}

impl App {
    fn join(media: &Media, room: &str, member: u64) -> Self {
        Self::join_with(media, &pass(room, member))
    }

    fn join_with(media: &Media, pass: &CallPass) -> Self {
        let (session, mut facts): (Session, Facts) = media.join(pass, &DeviceChoice::default());
        let told = Arc::new(Mutex::new(Vec::new()));
        let all = Arc::clone(&told);
        tokio::spawn(async move {
            while let Some(fact) = facts.next().await {
                all.lock().expect("a lock").push((Instant::now(), fact));
            }
        });
        Self { session, told }
    }

    fn tile(&self, kind: TileKind) -> Tile {
        Tile {
            seat: self.session.seat(),
            kind,
        }
    }

    /// Waits until the latest fact of a kind is as it should be.
    async fn until<T>(&self, what: &str, find: impl Fn(&Fact) -> Option<T>) -> (Instant, T) {
        self.until_within(what, 15, find).await
    }

    async fn until_within<T>(
        &self,
        what: &str,
        seconds: u64,
        find: impl Fn(&Fact) -> Option<T>,
    ) -> (Instant, T) {
        for _ in 0..seconds * 100 {
            {
                let told = self.told.lock().expect("a lock");
                let latest = told
                    .iter()
                    .rev()
                    .find_map(|(at, it)| Some((*at, find(it)?)));
                if let Some(latest) = latest {
                    return latest;
                }
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("{what}: {:#?}", self.told.lock().expect("a lock"));
    }

    fn person(&self, seat: CallSeat) -> Option<Person> {
        let told = self.told.lock().expect("a lock");
        let people = told.iter().rev().find_map(|(_, it)| match it {
            Fact::People(people) => Some(people),
            _ => None,
        });
        people?.iter().find(|it| it.seat == seat).copied()
    }

    async fn until_person(&self, seat: CallSeat, is_so: impl Fn(&Person) -> bool) -> Duration {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(15) {
            if self.person(seat).is_some_and(|it| is_so(&it)) {
                return start.elapsed();
            }
            sleep(Duration::from_millis(5)).await;
        }
        panic!("{:#?}", self.person(seat));
    }

    async fn until_line(&self, line: Line, seconds: u64) -> Instant {
        let is_it = |it: &Fact| (*it == Fact::Line(line)).then_some(());
        self.until_within("a line", seconds, is_it).await.0
    }

    async fn until_tile(&self, tile: Tile) {
        for _ in 0..1500 {
            {
                let told = self.told.lock().expect("a lock");
                let tiles = told.iter().rev().find_map(|(_, it)| match it {
                    Fact::Tiles(tiles) => Some(tiles.contains(&tile)),
                    _ => None,
                });
                if tiles == Some(true) {
                    return;
                }
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("no tile");
    }

    /// Frames in a second, how late they are at most of the time, and their size.
    async fn watch(&self, tile: Tile, span: Duration) -> (f64, u128, (usize, usize)) {
        let mut frames = self.session.frames(tile);
        let mut late = Vec::new();
        let mut count = 0;
        let mut size = (0, 0);
        let start = Instant::now();
        while let Some(rest) = span.checked_sub(start.elapsed()) {
            if let Ok(Some(frame)) = timeout(rest, frames.next()).await {
                count += 1;
                late.extend(age(&frame));
                size = frame.size();
            } else {
                break;
            }
        }
        late.sort_unstable();
        let rate = f64::from(count) / span.as_secs_f64();
        (rate, late.get(late.len() / 2).copied().unwrap_or(0), size)
    }
}

/// How long ago the made pattern was drawn, by the place of its bar. `None` if
/// there is hardly anything left of it at the edge.
fn age(frame: &Frame) -> Option<u128> {
    let now = now_ms();
    let row = first_row(frame);
    let bar = row.iter().position(|it| *it > 150)?;
    let drawn = bar as u128 * ROUND_MS / row.len() as u128;
    Some((now % ROUND_MS + ROUND_MS - drawn) % ROUND_MS)
}

/// How bright it is.
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "reads one row of the picture")]
fn first_row(frame: &Frame) -> Vec<u8> {
    use objc2_core_video::{
        CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
        CVPixelBufferUnlockBaseAddress,
    };

    let pixels = frame.pixels();
    let (width, _) = frame.size();
    let flags = CVPixelBufferLockFlags::ReadOnly;
    // SAFETY: Locked while it is read, and the first row is as long as it is wide.
    unsafe {
        assert_eq!(CVPixelBufferLockBaseAddress(&pixels, flags), 0);
        let row = CVPixelBufferGetBaseAddressOfPlane(&pixels, 0).cast::<u8>();
        let row = std::slice::from_raw_parts(row, width).to_vec();
        CVPixelBufferUnlockBaseAddress(&pixels, flags);
        row
    }
}

/// How bright it is.
#[cfg(not(target_os = "macos"))]
fn first_row(frame: &Frame) -> Vec<u8> {
    let (width, _) = frame.size();
    frame.buffer.to_i420().data().0[..width].to_vec()
}

/// The sound that each session receives, the latest last.
static HEARD: Mutex<Vec<(CallSeat, RemoteAudioTrack)>> = Mutex::new(Vec::new());

pub(crate) fn heard(seat: CallSeat, track: RemoteAudioTrack) {
    HEARD.lock().expect("a lock").push((seat, track));
}

/// How loud a session receives the others, over a second.
async fn loudness_at(seat: CallSeat) -> f64 {
    let track = {
        let all = HEARD.lock().expect("a lock");
        all.iter()
            .rev()
            .find(|it| it.0 == seat)
            .map(|it| it.1.clone())
    };
    let Some(track) = track else {
        return 0.;
    };
    let mut sound = NativeAudioStream::new(track.rtc_track(), 48_000, 1);
    let mut loudest: f64 = 0.;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(1) {
        if let Ok(Some(frame)) = timeout(Duration::from_millis(200), sound.next()).await {
            loudest = loudest.max(loudness_of(&frame.data));
        }
    }
    loudest
}

fn loudness_of(samples: &[i16]) -> f64 {
    let sum: f64 = samples.iter().map(|it| f64::from(*it).powi(2)).sum();
    #[expect(clippy::cast_precision_loss, reason = "480 samples")]
    let count = samples.len() as f64;
    (sum / count).sqrt()
}

/// Somebody with nothing of this crate, who hears one member.
struct Ear {
    room: Room,
    loudness: Arc<Mutex<f64>>,
    track: RemoteAudioTrack,
}

impl Ear {
    async fn join(room: &str, heard: CallSeat) -> Self {
        let who = helper(&["--token", room, &seat(99).to_string()]);
        let (room, mut events) = Room::connect(&url(), &who, RoomOptions::default())
            .await
            .expect("a room");
        let track = loop {
            if let Some(RoomEvent::TrackSubscribed {
                track: RemoteTrack::Audio(track),
                participant,
                ..
            }) = events.recv().await
                && participant.identity().as_str() == heard.to_string()
            {
                break track;
            }
        };
        let loudness = Arc::new(Mutex::new(0.));
        let mut sound = NativeAudioStream::new(track.rtc_track(), 48_000, 1);
        let heard = Arc::clone(&loudness);
        tokio::spawn(async move {
            while let Some(frame) = sound.next().await {
                *heard.lock().expect("a lock") = loudness_of(&frame.data);
            }
        });
        Self {
            room,
            loudness,
            track,
        }
    }

    fn loudness(&self) -> f64 {
        *self.loudness.lock().expect("a lock")
    }

    async fn packets(&self) -> u64 {
        let stats = self.track.get_stats().await.expect("numbers");
        let received = stats.into_iter().find_map(|it| match it {
            RtcStats::InboundRtp(it) => Some(it.received.packets_received),
            _ => None,
        });
        received.expect("numbers of the sound")
    }
}

/// Threads of this process, and its memory in MB.
fn threads_and_memory() -> (usize, usize) {
    let id = std::process::id().to_string();
    let ps = |words: &[&str]| {
        let output = Command::new("ps").args(words).arg(&id).output();
        String::from_utf8(output.expect("ps").stdout).expect("text")
    };
    let memory: usize = ps(&["-o", "rss=", "-p"]).trim().parse().expect("a number");
    // One line for each, after a heading.
    let threads = if cfg!(target_os = "macos") {
        "-M"
    } else {
        "-Lp"
    };
    (ps(&[threads]).lines().count() - 1, memory / 1024)
}

fn run(test: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build();
    runtime.expect("threads").block_on(test);
}

#[test]
#[ignore = "needs a LiveKit, scripts/livekit.py runs it"]
fn two_people_hear_and_see_each_other() {
    run(async {
        let media = Media::made().expect("threads");
        let before = threads_and_memory();
        let start = Instant::now();
        let rani = App::join(&media, "both", 1);
        let dewi = App::join(&media, "both", 2);
        rani.until_person(seat(2), |it| !it.is_muted).await;
        dewi.until_person(seat(1), |it| !it.is_muted).await;
        println!("both hear each other after {:?}", start.elapsed());
        // LiveKit tells only of the one who began last.
        let hears = |it: &Fact| matches!(it, Fact::Speaking(who) if who.len() == 2);
        dewi.until("both speak", |it| hears(it).then_some(())).await;

        let ear = Ear::join("both", seat(1)).await;
        sleep(Duration::from_secs(2)).await;
        println!("loudness {:.0}, 5657 was sent", ear.loudness());
        assert!((4000. ..7500.).contains(&ear.loudness()));
        for listener in [seat(1), seat(2)] {
            let loud = loudness_at(listener).await;
            println!("session {} hears {loud:.0}", listener.member.get());
            assert!(loud > 4000.);
        }

        // Nothing is received before somebody looks.
        rani.session.set_camera(true);
        rani.session.set_sharing(true);
        let (camera, screen) = (rani.tile(TileKind::Camera), rani.tile(TileKind::Screen));
        dewi.until_tile(camera).await;
        dewi.until_tile(screen).await;
        let second = Duration::from_secs(1);
        assert!(dewi.watch(camera, second).await.0 < 0.1);

        dewi.session.look_at(vec![camera]);
        dewi.watch(camera, 3 * second).await;
        let (rate, late, size) = dewi.watch(camera, 5 * second).await;
        println!("camera alone: {rate:.1} a second, {late} ms late, {size:?}");
        assert!(rate > 24. && late < 500 && size == (1280, 720));

        dewi.session.look_at(vec![camera, screen]);
        dewi.watch(screen, 3 * second).await;
        let ((rate, late, size), small) = tokio::join!(
            dewi.watch(screen, 5 * second),
            dewi.watch(camera, 5 * second)
        );
        println!("screen: {rate:.1} a second, {late} ms late, {size:?}");
        println!("camera next to it: {small:?}");
        assert!(rate > 10. && late < 700 && size == (1920, 1080));
        assert!(small.0 > 10. && small.2 == (320, 180));

        let four = [1, 2, 3].map(|member| Tile {
            seat: seat(member),
            kind: TileKind::Camera,
        });
        dewi.session.look_at(four.to_vec());
        dewi.watch(camera, 3 * second).await;
        let middle = dewi.watch(camera, 2 * second).await;
        println!("camera of three: {middle:?}");
        assert_eq!(middle.2, (640, 360));

        rani.session.look_at(vec![camera]);
        let own = rani.watch(camera, 2 * second).await;
        println!("own camera: {own:?}");
        assert!(own.0 > 24. && own.1 < 60);

        dewi.session.look_at(Vec::new());
        sleep(second).await;
        assert!(dewi.session.frames(camera).latest().is_none());
        assert!(dewi.watch(camera, 2 * second).await.0 < 0.1);

        late_joiner(&media, &rani).await;
        mute_and_words(&rani, &dewi, &ear).await;

        rani.session.set_camera(false);
        dewi.until_person(seat(1), |it| !it.has_camera).await;
        assert!(dewi.session.frames(camera).next().await.is_none());

        let removed = Instant::now();
        helper(&["--remove", "both", &seat(1).to_string()]);
        let at = rani.until_line(Line::Ended(End::Removed), 15).await;
        println!("removed after {:?}", at - removed);
        dewi.until("gone", |it| {
            matches!(it, Fact::People(all) if all.len() == 2).then_some(())
        })
        .await;

        drop(rani);
        drop(dewi);
        _ = ear.room.close().await;
        drop(ear);
        let after = threads_and_memory();
        println!("threads and MB before {before:?}, after {after:?}");
    });
}

/// Nothing of WebRTC, LiveKit, or a device was in a sample after it. macOS keeps
/// a worker or two of its own for a while, which is why one more is no leak.
#[test]
#[ignore = "needs a LiveKit, scripts/livekit.py runs it"]
fn nothing_is_left_after_a_call() {
    run(async {
        let media = Media::made().expect("threads");
        let mut left = Vec::new();
        for round in 0..6 {
            let rani = App::join(&media, &format!("round-{round}"), 1);
            rani.session.set_camera(true);
            rani.session.set_sharing(true);
            rani.until_tile(rani.tile(TileKind::Camera)).await;
            rani.until_tile(rani.tile(TileKind::Screen)).await;
            let told = Arc::downgrade(&rani.told);
            drop(rani);
            // The task that listens ends with the last fact.
            while told.strong_count() > 0 {
                sleep(Duration::from_millis(10)).await;
            }
            // Threads of tokio for work that waits go after ten idle seconds.
            sleep(Duration::from_secs(12)).await;
            left.push(threads_and_memory());
            if round == 5 && std::env::var_os("INUPM_SAMPLE").is_some() {
                let id = std::process::id().to_string();
                let sample = Command::new("sample").args([&id, "1"]).output();
                println!(
                    "{}",
                    String::from_utf8_lossy(&sample.expect("sample").stdout)
                );
            }
        }
        println!("threads and MB after each call: {left:?}");
        assert!(left.last().expect("rounds").0 <= left[0].0 + 1);
    });
}

async fn late_joiner(media: &Media, rani: &App) {
    let camera = rani.tile(TileKind::Camera);
    let start = Instant::now();
    let sari = App::join(media, "both", 3);
    sari.until_tile(camera).await;
    sari.session.look_at(vec![camera]);
    let first = timeout(Duration::from_secs(10), sari.session.frames(camera).next()).await;
    assert!(matches!(first, Ok(Some(_))));
    println!("a late one sees the camera after {:?}", start.elapsed());
    assert!(!sari.person(seat(1)).expect("Rani").is_muted);
}

async fn mute_and_words(rani: &App, dewi: &App, ear: &Ear) {
    rani.session.set_muted(true);
    let after = dewi.until_person(seat(1), |it| it.is_muted).await;
    sleep(Duration::from_secs(1)).await;
    let packets = ear.packets().await;
    sleep(Duration::from_secs(3)).await;
    let more = ear.packets().await - packets;
    println!(
        "muted after {after:?}: loudness {:.1}, {more} packets in 3 s",
        ear.loudness()
    );
    assert!(ear.loudness() < 1. && more == 0);
    rani.session.set_muted(false);
    dewi.until_person(seat(1), |it| !it.is_muted).await;
    sleep(Duration::from_secs(1)).await;
    assert!(ear.loudness() > 4000.);

    rani.session.set_hand(true);
    dewi.until_person(seat(1), |it| it.has_hand_up).await;
    rani.session.set_hand(false);
    dewi.until_person(seat(1), |it| !it.has_hand_up).await;
    for _ in 0..5 {
        rani.session.react(Reaction::Celebrate);
    }
    let celebrated = Fact::Reacted {
        seat: seat(1),
        reaction: Reaction::Celebrate,
    };
    dewi.until("a reaction", |it| (*it == celebrated).then_some(()))
        .await;
    sleep(Duration::from_millis(500)).await;
    for app in [rani, dewi] {
        let told = app.told.lock().expect("a lock");
        assert_eq!(told.iter().filter(|it| it.1 == celebrated).count(), 3);
    }
}

#[test]
#[ignore = "needs a LiveKit, scripts/livekit.py runs it"]
fn a_server_that_is_killed_and_comes_back() {
    run(async {
        let media = Media::made().expect("threads");
        let rani = App::join(&media, "back", 1);
        let dewi = App::join(&media, "back", 2);
        rani.session.set_camera(true);
        rani.session.set_hand(true);
        let camera = rani.tile(TileKind::Camera);
        dewi.until_tile(camera).await;
        // Among three it comes in the middle size.
        let three = [1, 2, 3].map(|member| Tile {
            seat: seat(member),
            kind: TileKind::Camera,
        });
        dewi.session.look_at(three.to_vec());
        assert!(dewi.watch(camera, Duration::from_secs(4)).await.0 > 5.);

        helper(&["--kill"]);
        // What was heard before does not count.
        HEARD.lock().expect("a lock").clear();
        let killed = Instant::now();
        for app in [&rani, &dewi] {
            let at = app.until_line(Line::Reconnecting, 30).await;
            println!("noticed after {:?}", at - killed);
        }
        sleep(Duration::from_secs(4)).await;
        helper(&["--start"]);
        let started = Instant::now();
        for app in [&rani, &dewi] {
            for _ in 0..4500 {
                let told = app
                    .told
                    .lock()
                    .expect("a lock")
                    .iter()
                    .rev()
                    .find_map(|it| match it.1 {
                        Fact::Line(line) => Some(line),
                        _ => None,
                    });
                if told == Some(Line::Connected) {
                    break;
                }
                sleep(Duration::from_millis(10)).await;
            }
        }
        dewi.until_person(seat(1), |it| {
            it.has_camera && it.has_hand_up && !it.is_muted
        })
        .await;
        println!("back {:?} after the start", started.elapsed());
        dewi.until_tile(camera).await;
        let seen = dewi.watch(camera, Duration::from_secs(8)).await;
        let loud = [loudness_at(seat(1)).await, loudness_at(seat(2)).await];
        println!("camera after that: {seen:?}, loudness {loud:.0?}");
        assert!(seen.0 > 10. && loud.iter().all(|it| *it > 4000.));
        // The new connection knows of no size that was asked for on the old one.
        assert_eq!(seen.2, (640, 360));
        rani.session.set_camera(false);
        dewi.until_person(seat(1), |it| !it.has_camera).await;

        helper(&["--kill"]);
        let killed = Instant::now();
        rani.until_within("tries again", 30, |it| {
            (*it == Fact::Line(Line::Reconnecting)).then_some(())
        })
        .await;
        sleep(Duration::from_secs(3)).await;
        // One leaves meanwhile, the other waits for the end.
        let leaving = Instant::now();
        let told = Arc::clone(&dewi.told);
        drop(dewi);
        let ended = |told: &Mutex<Vec<(Instant, Fact)>>, end| {
            let told = told.lock().expect("a lock");
            matches!(told.last(), Some((_, Fact::Line(Line::Ended(it)))) if *it == end)
        };
        while !ended(&told, End::Left) {
            assert!(leaving.elapsed() < Duration::from_secs(20));
            sleep(Duration::from_millis(10)).await;
        }
        println!("left without a server in {:?}", leaving.elapsed());
        rani.until_line(Line::Ended(End::Lost), 120).await;
        println!("gave up after {:?}", killed.elapsed());
        helper(&["--start"]);
    });
}

/// `INUPM_SOAK` is how many seconds.
#[test]
#[ignore = "needs a LiveKit, scripts/livekit.py runs it"]
fn memory_stays_where_it_is() {
    let seconds = std::env::var("INUPM_SOAK")
        .ok()
        .and_then(|it| it.parse().ok());
    let Some(seconds) = seconds.filter(|it: &u64| *it > 0) else {
        return;
    };
    run(async {
        let media = Media::made().expect("threads");
        let rani = App::join(&media, "long", 1);
        let dewi = App::join(&media, "long", 2);
        rani.session.set_camera(true);
        rani.session.set_sharing(true);
        dewi.session.set_camera(true);
        let all = vec![
            rani.tile(TileKind::Camera),
            rani.tile(TileKind::Screen),
            dewi.tile(TileKind::Camera),
        ];
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(seconds) {
            rani.session.look_at(all.clone());
            dewi.session.look_at(all.clone());
            let seen = dewi.watch(all[0], Duration::from_secs(15)).await;
            let now = threads_and_memory();
            println!(
                "{:>4} s: threads and MB {now:?}, {seen:?}",
                start.elapsed().as_secs()
            );
            dewi.session.look_at(Vec::new());
            dewi.session.set_camera(false);
            sleep(Duration::from_secs(2)).await;
            dewi.session.set_camera(true);
        }
    });
}

/// Opens nothing and asks for nothing.
#[test]
#[ignore = "looks at the devices of this computer"]
fn lists_what_is_plugged_in() {
    run(async {
        let media = Media::new().expect("threads");
        let start = Instant::now();
        let all = media.devices().await;
        let counts = [&all.microphones, &all.speakers, &all.cameras].map(Vec::len);
        println!("{counts:?} in {:?}", start.elapsed());
    });
}

/// Somebody with another program who sends as much as they can.
async fn flood(room: &str, member: u64, span: Duration) -> Room {
    let who = helper(&["--token", room, &seat(member).to_string()]);
    let joined = Room::connect(&url(), &who, RoomOptions::default()).await;
    let (room, _events) = joined.expect("a room");
    let me = room.local_participant();
    let start = Instant::now();
    let hands = async {
        for at in 0.. {
            let value = if at % 2 == 0 { "1" } else { "" };
            let hand = [("hand".to_owned(), value.to_owned())].into();
            _ = me.set_attributes(hand).await;
            if start.elapsed() > span {
                return at;
            }
        }
        0
    };
    let words = async {
        for at in 0.. {
            let packet = livekit::DataPacket {
                payload: vec![at_byte(at); 1000],
                topic: Some("reaction".into()),
                reliable: at % 2 == 0,
                ..Default::default()
            };
            _ = me.publish_data(packet).await;
            if start.elapsed() > span {
                return at;
            }
            if at % 64 == 0 {
                sleep(Duration::from_millis(1)).await;
            }
        }
        0
    };
    let (hands, words) = tokio::join!(hands, words);
    println!(
        "sent {hands} hands and {words} words in {:?}",
        start.elapsed()
    );
    room
}

fn at_byte(at: u32) -> u8 {
    at.to_le_bytes()[0]
}

/// Processor time of this process in seconds.
fn worked() -> f64 {
    let id = std::process::id().to_string();
    let output = Command::new("ps").args(["-o", "time=", "-p", &id]).output();
    let text = String::from_utf8(output.expect("ps").stdout).expect("text");
    let parts = text
        .trim()
        .split(':')
        .map(|it| it.parse::<f64>().expect("a number"));
    parts.fold(0., |sum, it| sum * 60. + it)
}

#[test]
#[ignore = "needs a LiveKit, scripts/livekit.py runs it"]
fn a_flood_of_words_and_hands_is_held_back() {
    run(async {
        let media = Media::made().expect("threads");
        let rani = App::join(&media, "flood", 1);
        rani.until_person(seat(1), |it| !it.is_muted).await;
        let span = Duration::from_secs(5);
        let (before, busy) = (threads_and_memory(), worked());
        let _room = flood("flood", 2, span).await;
        let told = |rani: &App| rani.told.lock().expect("a lock").len();
        let count = told(&rani);
        println!(
            "{count} facts, {before:?} then {:?}, {:.1} s of work",
            threads_and_memory(),
            worked() - busy
        );
        // It still answers at once.
        let start = Instant::now();
        rani.session.set_muted(true);
        rani.until_person(seat(1), |it| it.is_muted).await;
        println!("muted after {:?}", start.elapsed());
        assert!(start.elapsed() < Duration::from_millis(500));
        assert!(count < 200, "{count} facts");
    });
}

/// How many cameras and screens are open in this process.
fn open() -> usize {
    crate::capture::OPEN.load(std::sync::atomic::Ordering::Relaxed)
}

#[test]
#[ignore = "needs a LiveKit, scripts/livekit.py runs it"]
fn a_camera_goes_off_at_once_without_a_connection() {
    run(async {
        let media = Media::made().expect("threads");
        let rani = App::join(&media, "off", 1);
        rani.until_person(seat(1), |it| !it.is_muted).await;
        helper(&["--kill"]);
        rani.until_line(Line::Reconnecting, 30).await;
        rani.session.set_camera(true);
        sleep(Duration::from_secs(1)).await;
        println!("{} open while it reconnects", open());
        rani.session.set_camera(false);
        sleep(Duration::from_millis(500)).await;
        let left = open();
        helper(&["--start"]);
        assert_eq!(left, 0);
        rani.until_line(Line::Connected, 45).await;
        sleep(Duration::from_secs(2)).await;
        rani.session.set_camera(true);
        rani.until_person(seat(1), |it| it.has_camera).await;
    });
}

/// The system stops this process as it does when the computer sleeps.
#[test]
#[ignore = "needs a LiveKit, scripts/livekit.py runs it"]
fn a_computer_that_slept_comes_back_or_ends() {
    run(async {
        let media = Media::made().expect("threads");
        let rani = App::join(&media, "sleep", 1);
        rani.session.set_camera(true);
        rani.until_person(seat(1), |it| it.has_camera).await;
        let id = std::process::id();
        let words = format!("kill -STOP {id}; sleep 75; kill -CONT {id}");
        let mut sleeping = Command::new("sh").args(["-c", &words]).spawn().expect("sh");
        sleep(Duration::from_secs(2)).await;
        let awake = Instant::now();
        _ = sleeping.wait();
        sleep(Duration::from_secs(60)).await;
        for (at, fact) in rani.told.lock().expect("a lock").iter() {
            if matches!(fact, Fact::Line(_)) {
                println!(
                    "{:?} after waking: {fact:?}",
                    at.saturating_duration_since(awake)
                );
            }
        }
        println!("{} open", open());
        let person = rani.person(seat(1)).expect("Rani");
        let told = rani.told.lock().expect("a lock");
        let line = told.iter().rev().find_map(|it| match it.1 {
            Fact::Line(line) => Some(line),
            _ => None,
        });
        match line {
            Some(Line::Connected) => assert!(person.has_camera && !person.is_muted),
            Some(Line::Ended(_)) => assert_eq!(open(), 0),
            _ => panic!("{line:?}"),
        }
    });
}

#[test]
#[ignore = "needs a LiveKit, scripts/livekit.py runs it"]
fn whoever_comes_and_goes_quickly_leaves_nothing() {
    run(async {
        let media = Media::made().expect("threads");
        let mut left = Vec::new();
        for round in 0..30 {
            let rani = App::join(&media, "quick", 1);
            rani.session.set_camera(true);
            rani.session.set_sharing(true);
            sleep(Duration::from_millis(round * 13)).await;
            let told = Arc::clone(&rani.told);
            drop(rani);
            let start = Instant::now();
            while Arc::strong_count(&told) > 1 {
                assert!(start.elapsed() < Duration::from_secs(15), "round {round}");
                sleep(Duration::from_millis(5)).await;
            }
            let told = told.lock().expect("a lock");
            assert_eq!(
                told.last().expect("a fact").1,
                Fact::Line(Line::Ended(End::Left))
            );
            if round % 10 == 9 {
                left.push(threads_and_memory());
            }
        }
        sleep(Duration::from_secs(1)).await;
        println!("threads and MB: {left:?}");
        assert_eq!(open(), 0);
    });
}

#[test]
#[ignore = "needs a LiveKit, scripts/livekit.py runs it"]
fn a_chosen_window_is_shared_and_one_that_is_gone_is_not() {
    run(async {
        let media = Media::made().expect("threads");
        let rani = App::join(&media, "window", 1);
        let is_sharing = |it: &Person| it.is_sharing;
        let all = media.sources().await;
        rani.session.share(all[1].clone());
        rani.until_person(seat(1), is_sharing).await;
        assert_eq!(open(), 1);

        // What was shared before does not go on in its place.
        let gone = Source {
            kind: SourceKind::Window,
            title: "Closed".into(),
            id: 99,
        };
        for _ in 0..2 {
            rani.told.lock().expect("a lock").clear();
            rani.session.share(gone.clone());
            let is_it = |it: &Fact| (*it == Fact::Trouble(Trouble::ScreenGone)).then_some(());
            rani.until("a trouble", is_it).await;
            rani.until_person(seat(1), |it| !it.is_sharing).await;
            assert_eq!(open(), 0);
        }

        // What is chosen while another one still opens counts, also if that one fails.
        rani.told.lock().expect("a lock").clear();
        rani.session.share(gone);
        sleep(Duration::from_millis(10)).await;
        rani.session.share(all[0].clone());
        rani.until_person(seat(1), is_sharing).await;
        let is_gone = |it: &(Instant, Fact)| it.1 == Fact::Trouble(Trouble::ScreenGone);
        assert!(!rani.told.lock().expect("a lock").iter().any(is_gone));

        rani.session.set_sharing(false);
        rani.until_person(seat(1), |it| !it.is_sharing).await;
        // Without a source the system asks, and the made one answers at once.
        rani.session.set_sharing(true);
        rani.until_person(seat(1), is_sharing).await;
    });
}

/// Whoever believes that they are heard has to be.
#[test]
#[ignore = "needs a LiveKit, scripts/livekit.py runs it"]
fn what_livekit_does_not_take_is_said() {
    run(async {
        let media = Media::made().expect("threads");
        let token = helper(&["--listener", "listener", &seat(1).to_string()]);
        let rani = App::join_with(
            &media,
            &CallPass {
                token,
                ..pass("listener", 1)
            },
        );
        rani.session.set_camera(true);
        for trouble in [Trouble::MicrophoneFailed, Trouble::CameraFailed] {
            let is_it = |it: &Fact| (*it == Fact::Trouble(trouble)).then_some(());
            rani.until_within("a trouble", 40, is_it).await;
        }
        rani.until_person(seat(1), |it| it.is_muted && !it.has_camera)
            .await;
        assert_eq!(open(), 0);
    });
}

#[test]
#[ignore = "takes a while"]
fn a_server_that_never_answers_is_given_up() {
    run(async {
        let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = silent.local_addr().expect("a port").port();
        let mut pass = CallPass {
            url: format!("ws://127.0.0.1:{port}"),
            ..plain_pass(1)
        };
        pass.token = "none".into();
        let media = Media::made().expect("threads");
        let (_session, mut facts) = media.join(&pass, &DeviceChoice::default());
        let start = Instant::now();
        let ended = async {
            loop {
                if let Some(Fact::Line(Line::Ended(end))) = facts.next().await {
                    return end;
                }
            }
        };
        let ended = timeout(Duration::from_secs(60), ended).await;
        println!("{ended:?} after {:?}", start.elapsed());
        assert_eq!(ended, Ok(End::Lost));
    });
}

/// It went wrong one time in six, so it is done many times.
#[test]
#[ignore = "scripts/livekit.py runs this"]
fn the_own_camera_does_not_stop_those_of_the_others() {
    run(async {
        let media = Media::made().expect("threads");
        for round in 0..6 {
            let pairs: Vec<_> = (0..4)
                .map(|pair| {
                    let room = format!("cameras-{round}-{pair}");
                    let rani = App::join(&media, &room, 1);
                    (rani, App::join(&media, &room, 2))
                })
                .collect();
            for (rani, dewi) in &pairs {
                rani.until_person(dewi.session.seat(), |_| true).await;
                rani.session.set_camera(true);
            }
            for (rani, dewi) in &pairs {
                let tile = rani.tile(TileKind::Camera);
                dewi.until_tile(tile).await;
                dewi.session.look_at(vec![tile]);
            }
            sleep(Duration::from_millis(100 + 200 * round)).await;
            for (_, dewi) in &pairs {
                dewi.session.set_camera(true);
            }
            sleep(Duration::from_secs(3)).await;
            for (rani, dewi) in &pairs {
                let tile = rani.tile(TileKind::Camera);
                let (rate, ..) = dewi.watch(tile, Duration::from_millis(500)).await;
                assert!(rate > 2., "round {round}: {rate} a second");
            }
        }
    });
}

#[test]
#[ignore = "scripts/livekit.py runs this"]
fn whoever_looks_away_and_back_sees_everyone_again() {
    run(async {
        let media = Media::made().expect("threads");
        let all = [1, 2, 3].map(|member| App::join(&media, "back", member));
        let [rani, others @ ..] = &all;
        for it in others {
            it.session.set_camera(true);
        }
        let tiles = others.each_ref().map(|it| it.tile(TileKind::Camera));
        for tile in tiles {
            rani.until_tile(tile).await;
        }
        for away in [0, 60, 200, 700, 1200, 2500, 60, 0] {
            rani.session.look_at(tiles.to_vec());
            sleep(Duration::from_millis(500)).await;
            for tile in tiles {
                let (rate, ..) = rani.watch(tile, Duration::from_secs(1)).await;
                assert!(rate > 5., "after {away} ms: {rate} a second");
            }
            rani.session.look_at(Vec::new());
            sleep(Duration::from_millis(away)).await;
        }
    });
}
