//! Opens a device of this computer and sends what it gives. Each function is a
//! job of the room, and dropping what it returned closes the device again.

use std::{future::pending, sync::Arc, time::Duration};

use livekit::{
    options::{TrackPublishOptions, VideoCodec, VideoEncoderBackend, VideoEncoding},
    prelude::{LocalAudioTrack, LocalParticipant, LocalTrack, LocalVideoTrack},
    track::TrackSource,
    webrtc::{
        audio_source::RtcAudioSource,
        video_source::{RtcVideoSource, VideoResolution, native::NativeVideoSource},
    },
};
use tokio::{sync::oneshot, sync::watch, task::JoinHandle, time::sleep};

use crate::{
    Source, Text, Tile, TileKind,
    camera::{self, Sense},
    capture::{self, Capture, Opening},
    frames::Pictures,
    made,
    people::NARROW,
    session::Wanted,
};

/// A camera that is on and still shows nothing after this time never will.
const PATIENCE: Duration = Duration::from_secs(10);
/// Every Mac encodes H.264 in hardware. What a library finds elsewhere may not, and
/// then nothing takes its place.
const ENCODER: VideoEncoderBackend = if cfg!(target_os = "macos") {
    VideoEncoderBackend::Auto
} else {
    VideoEncoderBackend::Software
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The system does not allow it.
    Refused,
    /// There is none, or another program does not let go of it.
    Missing,
    /// The screen or window that was chosen is not there any more.
    Gone,
    /// This system has no way to share a screen.
    Impossible,
    /// Nobody chose a screen, or LiveKit did not take it.
    Dropped,
    /// It was given up for a newer wish, which still counts.
    Unwanted,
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
    pub over: oneshot::Receiver<Failure>,
    pub camera: Option<Text>,
    pub source: Option<Source>,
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
    wanted: Wanted,
    mut wants: watch::Receiver<Wanted>,
) -> Result<Opened, Failure> {
    let chosen = wanted.source.clone();
    // Also if another screen or window was chosen meanwhile.
    let is_over = |it: &Wanted| {
        !is_wanted(it, tile.kind) || (tile.kind == TileKind::Screen && it.source != chosen)
    };
    let (opened, size) = tokio::select! {
        opened = open(tile, is_made, wanted, pictures) => opened?,
        _ = wants.wait_for(is_over) => return Err(Failure::Unwanted),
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
    let range = if cfg!(target_os = "macos") {
        ""
    } else {
        NARROW
    };
    let track = LocalVideoTrack::create_video_track(&format!("{name}{range}"), source);
    let publishing = me.publish_track(LocalTrack::Video(track), options);
    tokio::pin!(publishing);
    let is_wanted = tokio::select! {
        published = &mut publishing => {
            published.map_err(|_| Failure::Dropped)?;
            true
        }
        _ = wants.wait_for(is_over) => false,
    };
    if !is_wanted {
        // Without a connection LiveKit takes up to a minute, and the device does
        // not stay open for that. What was begun ends, so that the room finds it.
        drop(opened);
        _ = publishing.await;
        return Err(Failure::Unwanted);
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
    wanted: Wanted,
    pictures: Arc<Pictures>,
) -> Result<(Opened, (usize, usize)), Failure> {
    let is_real_camera = tile.kind == TileKind::Camera && !is_made;
    let mut camera = None;
    if is_real_camera {
        // macOS asks the person, and only where there is a camera. Windows may hide
        // the cameras that it does not allow.
        let asks = cfg!(target_os = "macos");
        if !asks && !camera::is_allowed(Sense::Camera).await {
            return Err(Failure::Refused);
        }
        let there = camera::all();
        let found = there
            .iter()
            .find(|it| Some(&it.id) == wanted.choice.camera.as_ref());
        camera = found.or(there.first()).map(|it| it.id.clone());
        if camera.is_none() {
            return Err(Failure::Missing);
        }
        if asks && !camera::is_allowed(Sense::Camera).await {
            return Err(Failure::Refused);
        }
    }
    let source = wanted.source.filter(|_| tile.kind == TileKind::Screen);
    let opened = capture::open(tile, camera.clone(), source.clone(), is_made, pictures);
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
            let opened = Opened { capture, over, camera, source };
            Ok((opened, size.map_err(|_| failure)?))
        }
        why = &mut over => Err(why.unwrap_or(failure)),
        () = too_long => Err(failure),
    }
}

/// Three sizes at once, so that everyone gets the one that fits their tile.
/// H.264 is what every Mac encodes and decodes in hardware, and every other
/// computer in software.
fn camera_options() -> TrackPublishOptions {
    TrackPublishOptions {
        source: TrackSource::Camera,
        video_codec: VideoCodec::H264,
        video_encoding: Some(VideoEncoding {
            max_bitrate: 1_700_000,
            max_framerate: 30.,
        }),
        video_encoder: ENCODER,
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
        video_encoder: ENCODER,
        simulcast: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use livekit::webrtc::{MediaType, prelude::PeerConnectionFactory};

    use super::*;

    /// Whoever misses one of the two sees nobody, or is not seen.
    #[test]
    fn this_system_sends_and_receives_h264() {
        let factory = PeerConnectionFactory::default();
        let sent = factory.video_encoder_codecs(ENCODER);
        assert!(sent.iter().any(|it| it.as_str() == "h264"), "{sent:?}");
        let received = factory.get_rtp_receiver_capabilities(MediaType::Video);
        let names: Vec<_> = received.codecs.iter().map(|it| &it.mime_type).collect();
        let is_it = |it: &&String| it.eq_ignore_ascii_case("video/h264");
        assert!(names.iter().any(is_it), "{names:?}");
    }
}
