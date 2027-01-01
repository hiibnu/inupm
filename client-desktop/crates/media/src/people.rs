//! What LiveKit says about the people in a room, in the words of this crate.
//! Everything of the others is checked here: they are not trusted.

use std::time::{Duration, Instant};

use inupm_protocol::{CallSeat, limits::CALL_PICTURES};
use livekit::{
    Room,
    participant::{ConnectionQuality, Participant, RemoteParticipant},
    prelude::RemoteTrackPublication,
    track::{TrackSource, VideoQuality},
};

use crate::{Person, Quality, Reaction, Tile, TileKind};

pub(crate) const HAND: &str = "hand";
pub(crate) const REACTION: &str = "reaction";
const LONGEST_REACTION: usize = 16;
/// Ends the names of the pictures that keep to 16 to 235, as those of Windows and
/// Linux do. Macs use all 256 steps and have never said so. The decoder of a Mac
/// reads it in the stream, and the one in software says nothing about it.
pub(crate) const NARROW: &str = "-16-235";

pub(crate) fn seat_of(participant: &RemoteParticipant) -> Option<CallSeat> {
    participant.identity().as_str().parse().ok()
}

/// Whoever speaks now, the loudest first. The event of LiveKit names only those
/// who began, and not who goes on, so everyone in the room is asked.
pub(crate) fn speaking(room: &Room) -> Vec<CallSeat> {
    let me = Participant::Local(room.local_participant());
    let others = room.remote_participants().into_values();
    let all = [me].into_iter().chain(others.map(Participant::Remote));
    let mut speakers: Vec<_> = all.filter(Participant::is_speaking).collect();
    speakers.sort_by(|a, b| b.audio_level().total_cmp(&a.audio_level()));
    let seat = |it: &Participant| it.identity().as_str().parse().ok();
    speakers.iter().filter_map(seat).collect()
}

pub(crate) fn person(seat: CallSeat, participant: &RemoteParticipant) -> Person {
    let has = |source| {
        let mut tracks = participant.track_publications().into_values();
        tracks.any(|it| it.source() == source && !it.is_muted())
    };
    Person {
        seat,
        is_muted: !has(TrackSource::Microphone),
        has_camera: has(TrackSource::Camera),
        has_hand_up: participant
            .attributes()
            .get(HAND)
            .is_some_and(|it| it == "1"),
        is_sharing: has(TrackSource::Screenshare),
        quality: quality(participant.connection_quality()),
    }
}

pub(crate) fn quality(quality: ConnectionQuality) -> Quality {
    match quality {
        ConnectionQuality::Excellent | ConnectionQuality::Good => Quality::Good,
        ConnectionQuality::Poor => Quality::Poor,
        ConnectionQuality::Lost => Quality::Lost,
    }
}

/// The tile of something that is received, `None` for sound.
pub(crate) fn tile_of(seat: CallSeat, track: &RemoteTrackPublication) -> Option<Tile> {
    let kind = match track.source() {
        TrackSource::Camera => TileKind::Camera,
        TrackSource::Screenshare => TileKind::Screen,
        _ => return None,
    };
    Some(Tile { seat, kind })
}

/// Whether its pictures use all 256 steps.
pub(crate) fn is_wide(name: &str) -> bool {
    !name.ends_with(NARROW)
}

/// At most so many as may be received. The rest of the list is ignored.
pub(crate) fn seen(tiles: &[Tile]) -> &[Tile] {
    &tiles[..tiles.len().min(CALL_PICTURES)]
}

/// How large the cameras are that share the window with the others. A screen
/// always comes as it is, and next to it the people are small.
pub(crate) fn camera_quality(seen: &[Tile]) -> VideoQuality {
    let has_screen = seen.iter().any(|it| it.kind == TileKind::Screen);
    match seen.len() {
        0..=2 if !has_screen => VideoQuality::High,
        3..=6 if !has_screen => VideoQuality::Medium,
        _ => VideoQuality::Low,
    }
}

const REACTIONS: [(Reaction, &str); 6] = [
    (Reaction::Agree, "agree"),
    (Reaction::Love, "love"),
    (Reaction::Done, "done"),
    (Reaction::Seen, "seen"),
    (Reaction::Celebrate, "celebrate"),
    (Reaction::Funny, "funny"),
];

pub(crate) fn word(reaction: Reaction) -> &'static str {
    let found = REACTIONS.iter().find(|it| it.0 == reaction);
    found.map_or("", |it| it.1)
}

/// One of another application, if this one knows it.
pub(crate) fn reaction(topic: Option<&str>, payload: &[u8]) -> Option<Reaction> {
    if topic != Some(REACTION) || payload.len() > LONGEST_REACTION {
        return None;
    }
    let found = REACTIONS.iter().find(|it| it.1.as_bytes() == payload);
    found.map(|it| it.0)
}

/// Three in any second and no more.
#[derive(Default)]
pub(crate) struct Pace([Option<Instant>; 3]);

impl Pace {
    pub fn allows(&mut self, now: Instant) -> bool {
        let second = Duration::from_secs(1);
        let is_free =
            |it: &&mut Option<Instant>| it.is_none_or(|it| now.duration_since(it) >= second);
        let free = self.0.iter_mut().find(is_free);
        free.map(|it| *it = Some(now)).is_some()
    }
}

#[cfg(test)]
mod tests {
    use inupm_protocol::{ContentId, MemberId};

    use super::*;

    #[test]
    fn only_known_reactions_count_and_not_too_many() {
        for (it, text) in REACTIONS {
            assert_eq!(word(it), text);
            assert_eq!(reaction(Some(REACTION), text.as_bytes()), Some(it));
        }
        assert_eq!(reaction(Some(REACTION), b"boom"), None);
        assert_eq!(reaction(Some("other"), b"love"), None);
        assert_eq!(reaction(None, b"love"), None);

        let mut pace = Pace::default();
        let now = Instant::now();
        let after = |ms| now + Duration::from_millis(ms);
        let allowed = [0, 100, 200, 300, 999, 1000, 1050, 1100].map(|ms| pace.allows(after(ms)));
        assert_eq!(allowed, [true, true, true, false, false, true, false, true]);
    }

    #[test]
    fn many_pictures_are_small() {
        let tile = |member, kind| Tile {
            seat: CallSeat {
                member: MemberId::new(member).expect("an ID"),
                stay: ContentId::new(1).expect("an ID"),
            },
            kind,
        };
        let cameras: Vec<_> = (1..=12).map(|it| tile(it, TileKind::Camera)).collect();
        assert_eq!(seen(&cameras).len(), CALL_PICTURES);
        assert_eq!(camera_quality(&cameras[..2]), VideoQuality::High);
        assert_eq!(camera_quality(&cameras[..4]), VideoQuality::Medium);
        assert_eq!(camera_quality(seen(&cameras)), VideoQuality::Low);
        let shared = [cameras[0], tile(2, TileKind::Screen)];
        assert_eq!(camera_quality(&shared), VideoQuality::Low);
    }
}
