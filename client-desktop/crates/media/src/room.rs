//! The room at LiveKit, and the devices of this one while it is in there.
//!
//! [`stay`] is one loop. Whatever happened, [`Inside::settle`] compares what is
//! wanted with what is so and starts what is missing. Anything that waits runs as
//! a job beside the loop and comes back as [`Done`].

use std::{
    collections::HashMap,
    future::pending,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use futures_util::StreamExt as _;
use inupm_protocol::CallSeat;
use livekit::{
    DataPacket, DisconnectReason, Room, RoomEvent, RoomOptions,
    prelude::{
        ConnectionState, LocalTrackPublication, RemoteParticipant, RemoteTrack, RemoteVideoTrack,
        TrackSid,
    },
    track::{TrackSource, VideoQuality},
    webrtc::video_stream::native::NativeVideoStream,
};
use tokio::{
    sync::{mpsc, watch},
    task::{JoinSet, spawn_blocking},
    time::{MissedTickBehavior, interval, sleep},
};

use crate::{
    DeviceChoice, Devices, End, Fact, Line, Person, Reaction, Source, Text, Tile, TileKind,
    Trouble, camera,
    capture::Capture,
    frames::Pictures,
    made,
    people::{self, Pace},
    pixels,
    publish::{self, Failure, Microphone, Opened, Task, is_wanted},
    session::{Place, Wanted},
    sound::Sound,
};

/// How often it looks for devices that came or went.
const LOOK: Duration = Duration::from_secs(2);
/// How often at most it follows what the others do. Someone with another program
/// can change something a thousand times in a second, and every [`Fact`] costs the
/// thread that draws.
const PAUSE: Duration = Duration::from_millis(50);

pub(crate) fn devices(is_made: bool) -> Devices {
    if is_made {
        return Devices::default();
    }
    with_cameras(Sound::new().map(|it| it.devices()))
}

/// A computer without sound has its cameras all the same.
fn with_cameras(sound: Option<Devices>) -> Devices {
    Devices {
        cameras: camera::all(),
        ..sound.unwrap_or_default()
    }
}

/// Stays until the application lets go of its session, or LiveKit ends it.
pub(crate) async fn stay((url, token): (&str, &str), place: Place) -> End {
    let Place {
        mut wants,
        mut reacted,
        ..
    } = place;
    // Elsewhere the application keeps the computer awake, by GPUI.
    #[cfg(target_os = "macos")]
    let _awake = crate::awake::Awake::during_a_call();
    // An error means that nobody listens any more, and then the session goes too.
    _ = place.tell.send(Fact::Line(Line::Connecting));
    let mut options = RoomOptions::default();
    options.auto_subscribe = false;
    options.dynacast = true;
    // With one for both ways, the own camera negotiates the pictures of the others
    // again, and now and then WebRTC shows none of them after that.
    options.single_peer_connection = false;
    // It takes a moment, and the microphone waits for it.
    let choice = wants.borrow().choice.clone();
    let looked_for = choice.clone();
    let first_look =
        (!place.is_made).then(|| spawn_blocking(move || look_for(None, &choice, false)));
    let mut leaving = wants.clone();
    let joined = tokio::select! {
        joined = Room::connect(url, token, options) => joined,
        () = async { while leaving.changed().await.is_ok() {} } => return End::Left,
    };
    let Ok((room, mut events)) = joined else {
        return End::Lost;
    };
    _ = place.tell.send(Fact::Line(Line::Connected));
    let mut inside = Inside {
        room: &room,
        seat: place.seat,
        is_made: place.is_made,
        wants: wants.clone(),
        wanted: place.wanted,
        pictures: place.pictures,
        tell: place.tell,
        jobs: JoinSet::new(),
        microphone: Own::Off,
        camera: Own::Off,
        screen: Own::Off,
        number: 0,
        sound: None,
        is_looking: first_look.is_some(),
        looked_for,
        devices: None,
        is_hand_up: false,
        is_telling: false,
        received: HashMap::new(),
        qualities: HashMap::new(),
        paces: HashMap::new(),
        people: Vec::new(),
        tiles: Vec::new(),
        speaking: Vec::new(),
        followed: None,
    };
    if let Some(first) = first_look {
        inside
            .jobs
            .spawn(async { Done::Looked(first.await.unwrap_or_default()) });
    }
    let mut look = interval(LOOK);
    look.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let end = loop {
        let wanted = wants.borrow_and_update().clone();
        inside.settle(&wanted);
        tokio::select! {
            changed = wants.changed() => if changed.is_err() {
                break End::Left;
            },
            Some(reaction) = reacted.recv() => inside.react(reaction),
            event = events.recv() => match event {
                Some(RoomEvent::Disconnected { reason }) => break why(reason),
                Some(event) => inside.hear(event),
                None => break End::Lost,
            },
            Some(done) = inside.jobs.join_next() => if let Ok(done) = done {
                inside.finish(done);
            },
            // Comes to `settle` again, where the time is up now.
            () = pause(inside.followed) => {}
            _ = look.tick(), if !inside.is_made => inside.look(&wanted.choice),
        }
    };
    // The devices first: closing may wait for a connection that is not there.
    drop(inside);
    // An error means that it is closed already. Without this it was seen to panic.
    _ = room.close().await;
    end
}

/// Until the others may be followed again, if somebody waits for it.
async fn pause(followed: Option<Followed>) {
    match followed {
        Some(it) if it.is_behind => sleep(PAUSE.saturating_sub(it.at.elapsed())).await,
        _ => pending().await,
    }
}

fn why(reason: DisconnectReason) -> End {
    match reason {
        DisconnectReason::ClientInitiated => End::Left,
        DisconnectReason::ParticipantRemoved
        | DisconnectReason::RoomDeleted
        | DisconnectReason::DuplicateIdentity => End::Removed,
        _ => End::Lost,
    }
}

/// What a job brings back.
enum Done {
    Microphone(Result<Microphone, Failure>),
    /// With the source that was wanted when it began.
    Picture(TileKind, Option<Source>, Result<Opened, Failure>),
    /// The thread with this number has ended, also after it was told to.
    Over(TileKind, u64),
    Looked((Option<Sound>, Devices)),
    Hand {
        is_up: bool,
        is_done: bool,
    },
    Said,
}

/// A device of this computer.
enum Own<T> {
    Off,
    Opening,
    On(T),
}

struct Filming {
    _capture: Capture,
    camera: Option<Text>,
    source: Option<Source>,
    number: u64,
}

/// When it last followed the others, and whether something came after that.
#[derive(Clone, Copy)]
struct Followed {
    at: Instant,
    is_behind: bool,
}

#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
struct Inside<'a> {
    room: &'a Room,
    seat: CallSeat,
    is_made: bool,
    wants: watch::Receiver<Wanted>,
    wanted: Weak<watch::Sender<Wanted>>,
    pictures: Arc<Pictures>,
    tell: mpsc::UnboundedSender<Fact>,
    jobs: JoinSet<Done>,
    /// Never sends before `devices` is there: then the sound part is ready.
    microphone: Own<Microphone>,
    camera: Own<Filming>,
    screen: Own<Filming>,
    /// Counts the threads that were started.
    number: u64,
    /// `None` also while a job has it.
    sound: Option<Sound>,
    is_looking: bool,
    looked_for: DeviceChoice,
    devices: Option<Devices>,
    /// What LiveKit knows of the hand, and whether it is being told.
    is_hand_up: bool,
    is_telling: bool,
    received: HashMap<Tile, (TrackSid, Task)>,
    qualities: HashMap<Tile, VideoQuality>,
    paces: HashMap<CallSeat, Pace>,
    people: Vec<Person>,
    tiles: Vec<Tile>,
    speaking: Vec<CallSeat>,
    followed: Option<Followed>,
}

impl Inside<'_> {
    /// Can run at any time and as often as one likes.
    fn settle(&mut self, wanted: &Wanted) {
        if !self.is_made && wanted.choice != self.looked_for {
            self.look(&wanted.choice);
        }
        self.settle_microphone(wanted.me.is_muted);
        self.settle_picture(TileKind::Camera, wanted);
        self.settle_picture(TileKind::Screen, wanted);
        self.settle_hand(wanted.me.has_hand_up);
        if let Some(it) = self.followed.as_mut().filter(|it| it.at.elapsed() < PAUSE) {
            it.is_behind = true;
            return;
        }
        self.followed = Some(Followed {
            at: Instant::now(),
            is_behind: false,
        });
        self.tell_people(wanted.me.has_hand_up);
        self.tell_speaking();
        self.receive(people::seen(&wanted.tiles));
    }

    fn settle_microphone(&mut self, is_muted: bool) {
        for track in self.sent(TrackSource::Microphone) {
            if track.is_muted() != is_muted {
                if is_muted {
                    track.mute();
                } else {
                    track.unmute();
                }
            }
        }
        let is_ready = self.is_made || self.devices.is_some();
        if is_ready && !is_muted && matches!(self.microphone, Own::Off) {
            self.microphone = Own::Opening;
            let devices = self.devices.as_ref();
            let is_there = devices.is_some_and(|it| !it.microphones.is_empty());
            let me = self.room.local_participant();
            let opening = publish::microphone(me, self.is_made, is_there, self.wants.clone());
            self.jobs.spawn(async { Done::Microphone(opening.await) });
        }
    }

    fn settle_picture(&mut self, kind: TileKind, wanted: &Wanted) {
        let is_wanted = is_wanted(wanted, kind);
        let own = self.own(kind);
        // Another source that was chosen meanwhile opens next.
        let is_right = |it: &Filming| kind == TileKind::Camera || it.source == wanted.source;
        if matches!(own, Own::On(it) if !is_wanted || !is_right(it)) {
            *own = Own::Off;
        }
        if !matches!(own, Own::Off) {
            return;
        }
        // Also one that LiveKit sent again after a lost connection.
        for track in self.sent(source_of(kind)) {
            let me = self.room.local_participant();
            self.jobs.spawn(async move {
                // An error means that it is gone already.
                _ = me.unpublish_track(&track.sid()).await;
                Done::Said
            });
        }
        if is_wanted {
            *self.own(kind) = Own::Opening;
            let tile = Tile {
                seat: self.seat,
                kind,
            };
            let me = self.room.local_participant();
            let pictures = Arc::clone(&self.pictures);
            let (wants, source) = (self.wants.clone(), wanted.source.clone());
            let wanted = wanted.clone();
            let opening = publish::picture(me, tile, self.is_made, pictures, wanted, wants);
            self.jobs
                .spawn(async move { Done::Picture(kind, source, opening.await) });
        }
    }

    fn settle_hand(&mut self, is_up: bool) {
        if self.is_telling || self.is_hand_up == is_up {
            return;
        }
        self.is_telling = true;
        let me = self.room.local_participant();
        self.jobs.spawn(async move {
            // LiveKit takes an attribute without a value away.
            let value = if is_up { "1" } else { "" };
            let hand = HashMap::from([(people::HAND.into(), value.into())]);
            let is_done = me.set_attributes(hand).await.is_ok();
            Done::Hand { is_up, is_done }
        });
    }

    /// Looks for devices beside the loop, and uses those of `choice`.
    fn look(&mut self, choice: &DeviceChoice) {
        if self.is_looking {
            return;
        }
        self.is_looking = true;
        self.looked_for = choice.clone();
        let (sound, choice) = (self.sound.take(), choice.clone());
        let is_recording = matches!(self.microphone, Own::On(_));
        self.jobs
            .spawn_blocking(move || Done::Looked(look_for(sound, &choice, is_recording)));
    }

    fn finish(&mut self, done: Done) {
        match done {
            Done::Microphone(Ok(microphone)) => self.microphone = Own::On(microphone),
            Done::Microphone(Err(failure)) => {
                self.microphone = Own::Off;
                let is_wanted = !self.wants.borrow().me.is_muted;
                self.take_back(|me| me.is_muted = true);
                match failure {
                    Failure::Refused => self.trouble(Trouble::MicrophoneRefused),
                    Failure::Missing => self.trouble(Trouble::NoMicrophone),
                    _ if is_wanted => self.trouble(Trouble::MicrophoneFailed),
                    _ => {}
                }
            }
            Done::Picture(kind, _, Ok(opened)) => {
                self.number += 1;
                let number = self.number;
                *self.own(kind) = Own::On(Filming {
                    _capture: opened.capture,
                    camera: opened.camera,
                    source: opened.source,
                    number,
                });
                let over = opened.over;
                self.jobs.spawn(async move {
                    // An error, as the thread takes its end of it along.
                    _ = over.await;
                    Done::Over(kind, number)
                });
            }
            // What is wanted by now opens next.
            Done::Picture(kind, _, Err(Failure::Unwanted)) => *self.own(kind) = Own::Off,
            Done::Picture(kind, source, Err(failure)) => {
                *self.own(kind) = Own::Off;
                let is_wanted = is_wanted(&self.wants.borrow(), kind);
                // Another one was chosen meanwhile, and opens next.
                if is_wanted && kind == TileKind::Screen && self.wants.borrow().source != source {
                    return;
                }
                self.take_back_picture(kind);
                match (kind, failure) {
                    (TileKind::Camera, Failure::Refused) => self.trouble(Trouble::CameraRefused),
                    (TileKind::Camera, Failure::Missing) => self.trouble(Trouble::NoCamera),
                    (TileKind::Camera, Failure::Dropped) if is_wanted => {
                        self.trouble(Trouble::CameraFailed);
                    }
                    (TileKind::Screen, Failure::Gone) => self.trouble(Trouble::ScreenGone),
                    (TileKind::Screen, Failure::Impossible) => self.trouble(Trouble::NoSharing),
                    _ => {}
                }
            }
            Done::Over(kind, number) => {
                if matches!(self.own(kind), Own::On(it) if it.number == number) {
                    *self.own(kind) = Own::Off;
                    self.take_back_picture(kind);
                }
            }
            Done::Looked((sound, devices)) => {
                self.is_looking = false;
                self.sound = sound;
                self.found(devices);
                self.replace_camera();
            }
            Done::Hand { is_up, is_done } => {
                self.is_telling = false;
                if is_done {
                    self.is_hand_up = is_up;
                } else {
                    let is_up = self.is_hand_up;
                    self.take_back(|me| me.has_hand_up = is_up);
                }
            }
            Done::Said => {}
        }
    }

    fn found(&mut self, devices: Devices) {
        if self.devices.as_ref() == Some(&devices) {
            return;
        }
        let had_speaker = self
            .devices
            .as_ref()
            .is_none_or(|it| !it.speakers.is_empty());
        if had_speaker && devices.speakers.is_empty() {
            self.trouble(Trouble::NoSpeaker);
        }
        self.say(Fact::Devices(devices.clone()));
        self.devices = Some(devices);
    }

    /// Closes a camera that is unplugged or not the chosen one any more. As it is
    /// still wanted, the right one opens next.
    fn replace_camera(&mut self) {
        let Own::On(Filming {
            camera: Some(used), ..
        }) = &self.camera
        else {
            return;
        };
        let cameras = self.devices.iter().flat_map(|it| &it.cameras);
        let is_there = |id: &Text| cameras.clone().any(|it| it.id == *id);
        let chosen = self.looked_for.camera.as_ref().filter(|it| is_there(it));
        if !is_there(used) || chosen.is_some_and(|it| it != used) {
            self.camera = Own::Off;
        }
    }

    /// Something did not work: wanting it again is something new, and the
    /// application hears how it is, also if that is no news.
    fn take_back(&mut self, change: impl FnOnce(&mut Person)) {
        if let Some(wanted) = self.wanted.upgrade() {
            wanted.send_modify(|it| change(&mut it.me));
        }
        self.people.clear();
    }

    fn take_back_picture(&mut self, kind: TileKind) {
        self.take_back(|me| match kind {
            TileKind::Camera => me.has_camera = false,
            TileKind::Screen => me.is_sharing = false,
        });
    }

    fn react(&mut self, reaction: Reaction) {
        let pace = self.paces.entry(self.seat).or_default();
        if !pace.allows(Instant::now()) {
            return;
        }
        let me = self.room.local_participant();
        self.jobs.spawn(async move {
            let packet = DataPacket {
                payload: people::word(reaction).into(),
                topic: Some(people::REACTION.into()),
                reliable: false,
                ..Default::default()
            };
            // A lost one is not worth a second try.
            _ = me.publish_data(packet).await;
            Done::Said
        });
        self.say(Fact::Reacted {
            seat: self.seat,
            reaction,
        });
    }

    /// What does not show in the state of the room itself.
    fn hear(&mut self, event: RoomEvent) {
        match event {
            RoomEvent::Reconnecting => self.say(Fact::Line(Line::Reconnecting)),
            RoomEvent::Reconnected => {
                self.say(Fact::Line(Line::Connected));
                // It may have been a new connection, which knows of no hand.
                self.is_hand_up = false;
            }
            RoomEvent::DataReceived {
                payload,
                topic,
                participant: Some(participant),
                ..
            } => {
                let reaction = people::reaction(topic.as_deref(), &payload);
                if let (Some(seat), Some(reaction)) = (people::seat_of(&participant), reaction)
                    && self.paces.entry(seat).or_default().allows(Instant::now())
                {
                    self.say(Fact::Reacted { seat, reaction });
                }
            }
            RoomEvent::TrackSubscribed {
                track: RemoteTrack::Video(track),
                publication,
                participant,
            } => {
                let seat = people::seat_of(&participant);
                if let Some(tile) = seat.and_then(|it| people::tile_of(it, &publication)) {
                    let count = self.is_made.then(made::Count::default);
                    let is_wide = people::is_wide(&publication.name());
                    let pictures = Arc::clone(&self.pictures);
                    let frames = tokio::spawn(show(track, tile, is_wide, pictures, count));
                    self.received
                        .insert(tile, (publication.sid(), Task(frames)));
                    self.qualities.remove(&tile);
                }
            }
            // WebRTC plays it by itself. Only the tests and made media listen in.
            RoomEvent::TrackSubscribed {
                track: RemoteTrack::Audio(track),
                participant,
                ..
            } if self.is_made => {
                #[cfg(all(test, unix))]
                crate::tests::heard(self.seat, track.clone());
                if let Some(seat) = people::seat_of(&participant) {
                    self.jobs.spawn(async move {
                        made::listen(seat, track).await;
                        Done::Said
                    });
                }
            }
            RoomEvent::TrackUnsubscribed { publication, .. } => {
                self.received.retain(|_, it| it.0 != publication.sid());
            }
            RoomEvent::ParticipantDisconnected(participant) => {
                if let Some(seat) = people::seat_of(&participant) {
                    self.paces.remove(&seat);
                }
            }
            _ => {}
        }
    }

    fn tell_people(&mut self, has_hand_up: bool) {
        let mut others: Vec<_> = self.others();
        others.sort_by_key(|(seat, it)| (it.joined_at(), seat.stay.get()));
        let microphone = self.sent(TrackSource::Microphone);
        let me = Person {
            seat: self.seat,
            is_muted: microphone.iter().all(LocalTrackPublication::is_muted),
            has_camera: matches!(self.camera, Own::On(_)),
            has_hand_up,
            is_sharing: matches!(self.screen, Own::On(_)),
            quality: people::quality(self.room.local_participant().connection_quality()),
        };
        let others = others.iter().map(|(seat, it)| people::person(*seat, it));
        let people: Vec<_> = [me].into_iter().chain(others).collect();
        let tiles_of = |it: &Person| {
            let camera = it.has_camera.then_some(TileKind::Camera);
            let screen = it.is_sharing.then_some(TileKind::Screen);
            let seat = it.seat;
            let kinds = camera.into_iter().chain(screen);
            kinds.map(move |kind| Tile { seat, kind })
        };
        let tiles: Vec<_> = people.iter().flat_map(tiles_of).collect();
        if people != self.people {
            self.say(Fact::People(people.clone()));
            self.people = people;
        }
        if tiles != self.tiles {
            self.pictures.keep(&tiles);
            self.say(Fact::Tiles(tiles.clone()));
            self.tiles = tiles;
        }
    }

    fn tell_speaking(&mut self) {
        let speaking = people::speaking(self.room);
        if speaking != self.speaking {
            self.say(Fact::Speaking(speaking.clone()));
            self.speaking = speaking;
        }
    }

    /// Everyone is heard, and only those are seen that are on the screen.
    fn receive(&mut self, seen: &[Tile]) {
        self.pictures.look_at(seen);
        let tiles = &self.tiles;
        self.qualities.retain(|tile, _| tiles.contains(tile));
        // After a lost connection LiveKit shows the others before it uses the new
        // one, and what is asked for until then is lost without an error.
        if self.room.connection_state() != ConnectionState::Connected {
            return;
        }
        let quality = people::camera_quality(seen);
        for (seat, participant) in self.others() {
            let tracks = participant.track_publications();
            for track in tracks.values() {
                // Nobody has two of a kind, unless they are up to something.
                let source = track.source();
                let is_first = !tracks
                    .values()
                    .any(|it| it.source() == source && it.sid().as_str() < track.sid().as_str());
                let tile = people::tile_of(seat, track);
                let is_wanted = is_first
                    && match tile {
                        Some(tile) => seen.contains(&tile) && self.tiles.contains(&tile),
                        None => source == TrackSource::Microphone,
                    };
                // What was received once is only paused. LiveKit 0.15 forgets to say
                // so when the same picture is subscribed to again.
                let is_kept = is_first && (is_wanted || track.is_desired());
                if track.is_desired() != is_kept {
                    track.set_subscribed(is_kept);
                }
                let Some(tile) = tile.filter(|_| is_first && track.is_subscribed()) else {
                    continue;
                };
                if track.is_enabled() != is_wanted {
                    track.set_enabled(is_wanted);
                }
                if is_wanted
                    && track.simulcasted()
                    && self.qualities.insert(tile, quality) != Some(quality)
                {
                    track.set_video_quality(quality);
                }
            }
        }
    }

    /// Who has no seat is nobody of ours.
    fn others(&self) -> Vec<(CallSeat, RemoteParticipant)> {
        let others = self.room.remote_participants().into_values();
        others
            .filter_map(|it| Some((people::seat_of(&it)?, it)))
            .collect()
    }

    fn sent(&self, source: TrackSource) -> Vec<LocalTrackPublication> {
        let all = self.room.local_participant().track_publications();
        all.into_values()
            .filter(|it| it.source() == source)
            .collect()
    }

    fn own(&mut self, kind: TileKind) -> &mut Own<Filming> {
        match kind {
            TileKind::Camera => &mut self.camera,
            TileKind::Screen => &mut self.screen,
        }
    }

    fn trouble(&self, trouble: Trouble) {
        self.say(Fact::Trouble(trouble));
    }

    fn say(&self, fact: Fact) {
        // An error means that nobody listens any more.
        _ = self.tell.send(fact);
    }
}

/// Waits for the system. There is no [`Sound`] if that has none at all.
fn look_for(
    sound: Option<Sound>,
    choice: &DeviceChoice,
    is_recording: bool,
) -> (Option<Sound>, Devices) {
    let mut sound = sound.or_else(Sound::new);
    let heard = sound.as_mut().map(|it| it.settle(choice, is_recording));
    (sound, with_cameras(heard))
}

fn source_of(kind: TileKind) -> TrackSource {
    match kind {
        TileKind::Camera => TrackSource::Camera,
        TileKind::Screen => TrackSource::Screenshare,
    }
}

async fn show(
    track: RemoteVideoTrack,
    tile: Tile,
    is_wide: bool,
    pictures: Arc<Pictures>,
    mut count: Option<made::Count>,
) {
    // Holds one frame, the latest.
    let mut frames = NativeVideoStream::new(track.rtc_track());
    while let Some(frame) = frames.next().await {
        if let Some(frame) = pixels::received(&frame.buffer, is_wide) {
            if let Some(count) = &mut count {
                count.add(tile, frame.size());
            }
            pictures.show(tile, frame);
        }
    }
}
