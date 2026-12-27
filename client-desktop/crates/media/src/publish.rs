//! Opens a device of this computer and sends what it gives. Each function is a
//! job of the room, and dropping what it returned closes the device again.

use std::{future::pending, sync::Arc, time::Duration};

use livekit::{
    options::{TrackPublishOptions, VideoCodec, VideoEncoding},
    prelude::{LocalAudioTrack, LocalParticipant, LocalTrack, LocalVideoTrack},
    track::TrackSource,
    webrtc::{
        audio_source::RtcAudioSource,
        video_source::{RtcVideoSource, VideoResolution, native::NativeVideoSource},
    },
};
use tokio::{sync::oneshot, sync::watch, task::JoinHandle, time::sleep};

use crate::{
    Text, Tile, TileKind,
    camera::{self, Sense},
    capture::{self, Capture, Opening},
    frames::Pictures,
    made,
    session::Wanted,
};

/// A camera that is on and still shows nothing after this time never will.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// macOS does not allow it.
    Refused,
    /// There is none, or another program does not let go of it.
    Missing,
    /// Nobody chose a screen, it is not wanted any more, or LiveKit did not take it.
    Dropped,
}

/// Aborts a task with what it belongs to.
pub(crate) struct Task(pub JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The microphone that is sent. That of the computer is closed with `Sound`.
pub(crate) struct Microphone {
    _tone: Option<Task>,
}

pub(crate) struct Opened {
    pub capture: Capture,
    /// Ends when the device does.
    pub over: oneshot::Receiver<()>,
    pub camera: Option<Text>,
}

pub(crate) async fn microphone(
    me: LocalParticipant,
    is_made: bool,
    is_there: bool,
    mut wants: watch::Receiver<Wanted>,
) -> Result<Microphone, Failure> {
    let (source, tone) = if is_made {
        let source = made::microphone();
        let tone = Task(tokio::spawn(made::tone(source.clone())));
        (RtcAudioSource::Native(source), Some(tone))
    } else if !is_there {
        return Err(Failure::Missing);
    } else if !camera::is_allowed(Sense::Microphone).await {
        return Err(Failure::Refused);
    } else {
        (RtcAudioSource::Device, None)
    };
    let track = LocalAudioTrack::create_audio_track("microphone", source);
    let options = TrackPublishOptions {
        source: TrackSource::Microphone,
        ..Default::default()
    };
    let publishing = me.publish_track(LocalTrack::Audio(track.clone()), options);
    tokio::pin!(publishing);
    // Muting counts from the moment it is said, also before anything is sent.
    loop {
        if wants.borrow_and_update().me.is_muted {
            track.mute();
        } else {
            track.unmute();
        }
        tokio::select! {
            published = &mut publishing => {
                published.map_err(|_| Failure::Dropped)?;
                return Ok(Microphone { _tone: tone });
            }
            changed = wants.changed() => if changed.is_err() {
                return Err(Failure::Dropped);
            },
        }
    }
}

pub(crate) async fn picture(
    me: LocalParticipant,
    tile: Tile,
    is_made: bool,
    pictures: Arc<Pictures>,
    mut wants: watch::Receiver<Wanted>,
) -> Result<Opened, Failure> {
    let chosen = wants.borrow().choice.camera.clone();
    let (opened, size) = tokio::select! {
        opened = open(tile, is_made, chosen, pictures) => opened?,
        _ = wants.wait_for(|it| !is_wanted(it, tile.kind)) => return Err(Failure::Dropped),
    };
    let resolution = VideoResolution {
        width: u32::try_from(size.0).map_err(|_| Failure::Dropped)?,
        height: u32::try_from(size.1).map_err(|_| Failure::Dropped)?,
    };
    let is_screen = tile.kind == TileKind::Screen;
    let source = NativeVideoSource::new(resolution, is_screen);
    // It was empty: every capture gets one source.
    _ = opened.capture.sink.source.set(source.clone());
    let source = RtcVideoSource::Native(source);
    let (name, options) = match tile.kind {
        TileKind::Camera => ("camera", camera_options()),
        TileKind::Screen => ("screen", screen_options()),
    };
    let track = LocalVideoTrack::create_video_track(name, source);
    let publishing = me.publish_track(LocalTrack::Video(track), options);
    tokio::pin!(publishing);
    let is_wanted = tokio::select! {
        published = &mut publishing => {
            published.map_err(|_| Failure::Dropped)?;
            true
        }
        _ = wants.wait_for(|it| !is_wanted(it, tile.kind)) => false,
    };
    if !is_wanted {
        // Without a connection LiveKit takes up to a minute, and the device does
        // not stay open for that. What was begun ends, so that the room finds it.
        drop(opened);
        _ = publishing.await;
        return Err(Failure::Dropped);
    }
    Ok(opened)
}

pub(crate) fn is_wanted(wanted: &Wanted, kind: TileKind) -> bool {
    match kind {
        TileKind::Camera => wanted.me.has_camera,
        TileKind::Screen => wanted.me.is_sharing,
    }
}

/// Waits for the first picture, which says how large they are. For a screen that
/// is when the person has chosen one.
async fn open(
    tile: Tile,
    is_made: bool,
    chosen: Option<Text>,
    pictures: Arc<Pictures>,
) -> Result<(Opened, (usize, usize)), Failure> {
    let is_real_camera = tile.kind == TileKind::Camera && !is_made;
    let mut camera = None;
    if is_real_camera {
        let there = camera::all();
        let found = there.iter().find(|it| Some(&it.id) == chosen.as_ref());
        camera = found.or(there.first()).map(|it| it.id.clone());
        if camera.is_none() {
            return Err(Failure::Missing);
        }
        if !camera::is_allowed(Sense::Camera).await {
            return Err(Failure::Refused);
        }
    }
    let opened = capture::open(tile, camera.clone(), is_made, pictures);
    let Opening {
        capture,
        size,
        mut over,
    } = opened.ok_or(Failure::Dropped)?;
    let failure = match tile.kind {
        TileKind::Camera => Failure::Missing,
        TileKind::Screen => Failure::Dropped,
    };
    let too_long = async {
        if is_real_camera {
            sleep(PATIENCE).await;
        } else {
            pending::<()>().await;
        }
    };
    tokio::select! {
        size = size => {
            let opened = Opened { capture, over, camera };
            Ok((opened, size.map_err(|_| failure)?))
        }
        _ = &mut over => Err(failure),
        () = too_long => Err(failure),
    }
}

/// Three sizes at once, so that everyone gets the one that fits their tile.
/// H.264 is what every Mac encodes and decodes in hardware.
fn camera_options() -> TrackPublishOptions {
    TrackPublishOptions {
        source: TrackSource::Camera,
        video_codec: VideoCodec::H264,
        video_encoding: Some(VideoEncoding {
            max_bitrate: 1_700_000,
            max_framerate: 30.,
        }),
        simulcast: true,
        ..Default::default()
    }
}

/// One size, as small text cannot be read. It gets slower before it gets blurred.
fn screen_options() -> TrackPublishOptions {
    TrackPublishOptions {
        source: TrackSource::Screenshare,
        video_codec: VideoCodec::H264,
        video_encoding: Some(VideoEncoding {
            max_bitrate: 2_500_000,
            max_framerate: 15.,
        }),
        simulcast: false,
        ..Default::default()
    }
}
