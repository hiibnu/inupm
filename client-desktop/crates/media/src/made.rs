//! A tone and a moving pattern in place of microphone, camera, and screen, for
//! tests and for debug builds with `INUPM_MEDIA=made`. Nothing is played. What
//! arrives is counted on stderr, in numbers only, so that a script can tell
//! whether two applications hear and see each other.

use std::{
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use futures_util::StreamExt as _;
use inupm_protocol::CallSeat;
use livekit::{
    prelude::RemoteAudioTrack,
    webrtc::{
        audio_frame::AudioFrame,
        audio_source::{AudioSourceOptions, native::NativeAudioSource},
        audio_stream::native::NativeAudioStream,
    },
};

use crate::{
    Source, SourceKind, Tile, TileKind,
    capture::{Sink, every},
    pixels,
    publish::Failure,
};

const RATE: u32 = 48_000;
/// Of 8000 that the tone has. Less is only its beginning.
const LOUD: u16 = 5000;
/// 10 ms.
const SAMPLES: u32 = RATE / 100;
/// The bar crosses the picture in this time, so its place says when it was made.
pub(crate) const ROUND_MS: u128 = 4096;

pub(crate) fn microphone() -> NativeAudioSource {
    NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 100)
}

/// 440 Hz until the task is dropped. The source takes it in real time.
pub(crate) async fn tone(source: NativeAudioSource) {
    let mut at = 0;
    loop {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a sample stays within 8000"
        )]
        let sample = |step: u32| {
            let turns = f64::from(at + step) * 440. / f64::from(RATE);
            ((turns * std::f64::consts::TAU).sin() * 8000.) as i16
        };
        let frame = AudioFrame {
            data: (0..SAMPLES).map(sample).collect::<Vec<_>>().into(),
            sample_rate: RATE,
            num_channels: 1,
            samples_per_channel: SAMPLES,
        };
        if source.capture_frame(&frame).await.is_err() {
            return;
        }
        at = (at + SAMPLES) % RATE;
    }
}

/// What can be shared, in place of the screens and windows of this computer.
pub(crate) fn sources() -> Vec<Source> {
    let source = |kind, title: &str, id| Source {
        kind,
        title: title.into(),
        id,
    };
    vec![
        source(SourceKind::Screen, "", 1),
        source(SourceKind::Window, "Made window", 2),
    ]
}

/// A bright bar that moves to the right over the colour of the member. As with a
/// real one, a source that is gone is not replaced.
pub(crate) fn pattern(
    source: Option<&Source>,
    sink: &Sink,
    stopped: &Receiver<()>,
) -> Result<(), Failure> {
    if source.is_some_and(|it| !sources().contains(it)) {
        // Windows takes a moment too, in which people may choose another one.
        _ = stopped.recv_timeout(Duration::from_millis(50));
        return Err(Failure::Gone);
    }
    let tile = sink.tile();
    let size = match tile.kind {
        TileKind::Camera => (1280, 720),
        TileKind::Screen => (1920, 1080),
    };
    let width = size.0 as usize;
    let [colour, ..] = tile.seat.member.get().wrapping_mul(97).to_le_bytes();
    let mut next = Instant::now();
    loop {
        let frame = pixels::draw(size, |light, colours| {
            let from = usize::try_from(now_ms() % ROUND_MS).unwrap_or(0) * width / 4096;
            for row in light.bytes.chunks_mut(light.stride) {
                row.fill(64);
                row[from..width.min(from + width / 16)].fill(235);
            }
            for pair in colours.bytes.as_chunks_mut::<2>().0 {
                *pair = [colour, 255 - colour];
            }
        });
        if let Some(frame) = frame {
            sink.take(frame);
        }
        next += every(tile.kind);
        let rest = next.saturating_duration_since(Instant::now());
        if stopped.recv_timeout(rest) != Err(RecvTimeoutError::Timeout) {
            return Ok(());
        }
    }
}

/// Whether a second has passed since `since`, which then begins anew.
fn is_time(since: &mut Option<Instant>) -> bool {
    let is_time = since.is_none_or(|it| it.elapsed() >= Duration::from_secs(1));
    if is_time {
        *since = Some(Instant::now());
    }
    is_time
}

/// Tells how loud someone arrives: at once when it begins, then every second.
pub(crate) async fn listen(from: CallSeat, track: RemoteAudioTrack) {
    let mut sound = NativeAudioStream::new(track.rtc_track(), 48_000, 1);
    let (mut loudest, mut since) = (0, None);
    while let Some(frame) = sound.next().await {
        let loud = frame.data.iter().map(|it| it.unsigned_abs()).max();
        loudest = loudest.max(loud.unwrap_or(0));
        // Silence before the first sound is nothing to tell.
        if (since.is_some() || loudest > LOUD) && is_time(&mut since) {
            eprintln!("made {} sound {} {loudest}", now_ms(), from.member);
            loudest = 0;
        }
    }
}

/// Counts the pictures of one tile that arrive.
#[derive(Default)]
pub(crate) struct Count {
    pictures: u32,
    since: Option<Instant>,
}

impl Count {
    pub fn add(&mut self, tile: Tile, (width, height): (usize, usize)) {
        self.pictures += 1;
        if is_time(&mut self.since) {
            let (now, Tile { seat, kind }) = (now_ms(), tile);
            let count = std::mem::take(&mut self.pictures);
            let member = seat.member;
            eprintln!("made {now} {kind:?} {member} {count} {width}x{height}");
        }
    }
}

pub(crate) fn now_ms() -> u128 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |it| it.as_millis())
}
