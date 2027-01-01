//! The camera by V4L2, which gives the pictures as the camera sends them.

use std::{
    collections::HashMap,
    fs, io,
    os::unix::fs::MetadataExt,
    panic::catch_unwind,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, TryRecvError},
    },
};

use linuxvideo::{
    BufType, CapabilityFlags, Device as Camera, Fract,
    format::{FrameIntervals, FrameSizes, PixFormat, PixelFormat},
};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
};

use super::{
    Sense,
    offers::{Offer, best},
    raw::{Shape, kind_of, read},
};
use crate::{Device, capture::Sink, publish::Failure};

const LISTED: &str = "/sys/class/video4linux";
/// How late it may notice that it should stop.
const PAUSE: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 50_000_000,
};

struct Node {
    number: u32,
    path: PathBuf,
    id: String,
    name: String,
    is_refused: bool,
}

/// Linux asks nobody. Who may not open a camera is not in the right group, or sits
/// at another computer.
pub(crate) async fn is_allowed(sense: Sense) -> bool {
    sense == Sense::Microphone || nodes().iter().any(|it| !it.is_refused)
}

pub(crate) fn all() -> Vec<Device> {
    let device = |it: Node| Device {
        id: it.id.into(),
        name: it.name.into(),
    };
    nodes().into_iter().map(device).collect()
}

/// Every camera. Linux knows no usual one, so the lowest number comes first.
fn nodes() -> Vec<Node> {
    /// Whether a node films, by its path and the number of its entry, which is a new
    /// one each time something is plugged in. Opening a camera wakes it up, and this
    /// is asked for every few seconds.
    static KNOWN: Mutex<Option<HashMap<(PathBuf, u64), bool>>> = Mutex::new(None);

    let links = links();
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let before = known.take().unwrap_or_default();
    let mut now = HashMap::new();
    let mut found = Vec::new();
    for entry in fs::read_dir(LISTED).into_iter().flatten().flatten() {
        let file = entry.file_name().to_string_lossy().into_owned();
        let number = file.strip_prefix("video").and_then(|it| it.parse().ok());
        let (Some(number), Ok(about)) = (number, fs::metadata(entry.path())) else {
            continue;
        };
        let path = Path::new("/dev").join(&file);
        let key = (path.clone(), about.ino());
        let is_camera = before.get(&key).copied().map_or_else(|| look(&path), Ok);
        let is_refused = match is_camera {
            Ok(is_camera) => {
                // Virtual ones turn into a camera once a program sends pictures, and
                // there is nothing to wake up.
                if !is_virtual(&entry.path()) {
                    now.insert(key, is_camera);
                }
                if !is_camera {
                    continue;
                }
                false
            }
            // Only the first node of a camera films. The others cannot be told apart
            // without opening them.
            Err(error) if is_denied(&error) && value(&entry.path(), "index") == "0" => true,
            Err(_) => continue,
        };
        found.push(Node {
            number,
            id: links.get(&path).cloned().unwrap_or(file),
            name: value(&entry.path(), "name"),
            path,
            is_refused,
        });
    }
    *known = Some(now);
    found.sort_by_key(|it| it.number);
    found
}

fn value(entry: &Path, name: &str) -> String {
    let value = fs::read_to_string(entry.join(name)).unwrap_or_default();
    value.trim().into()
}

fn is_virtual(entry: &Path) -> bool {
    fs::canonicalize(entry).is_ok_and(|it| it.starts_with("/sys/devices/virtual"))
}

fn is_denied(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied
}

/// Names that stay the same: by the number of the device if it has one, or else by
/// the socket it is in.
fn links() -> HashMap<PathBuf, String> {
    let mut links = HashMap::new();
    for folder in ["/dev/v4l/by-path", "/dev/v4l/by-id"] {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names: Vec<_> = entries.map(|it| it.path()).collect();
        // One device can have two paths: always the same one stays.
        names.sort();
        for link in names {
            if let (Ok(path), Some(name)) = (fs::canonicalize(&link), link.file_name()) {
                links.insert(path, name.to_string_lossy().into_owned());
            }
        }
    }
    links
}

/// Whether it films in a way that is known here. Pictures of depth and heat, and
/// what a camera says about its pictures, have nodes too.
fn look(path: &Path) -> io::Result<bool> {
    // `linuxvideo` panics at answers that it does not expect.
    let looked = catch_unwind(|| {
        let camera = Camera::open(path)?;
        let able = camera.capabilities()?.device_capabilities();
        Ok(able.contains(CapabilityFlags::VIDEO_CAPTURE) && !formats(&camera).is_empty())
    });
    looked.unwrap_or(Ok(false))
}

fn formats(camera: &Camera) -> Vec<PixelFormat> {
    let offered = camera.formats(BufType::VIDEO_CAPTURE).map_while(Result::ok);
    let codes = offered.map(|it| it.pixel_format());
    codes
        .filter(|it| kind_of(it.as_fourcc()).is_some())
        .collect()
}

fn offers(camera: &Camera) -> Vec<(Offer, PixelFormat)> {
    let mut offers = Vec::new();
    for code in formats(camera) {
        let Some(kind) = kind_of(code.as_fourcc()) else {
            continue;
        };
        let sizes = match camera.frame_sizes(code) {
            Ok(FrameSizes::Discrete(all)) => {
                all.iter().map(|it| (it.width(), it.height())).collect()
            }
            // The driver takes the nearest one that it can.
            _ => vec![(1280, 720)],
        };
        for size in sizes {
            let rate = rate(camera, code, size);
            offers.push((Offer { size, rate, kind }, code));
        }
    }
    offers
}

/// The most pictures a second, but never more than [`film`] asks for. 0 if the
/// camera does not say.
fn rate(camera: &Camera, code: PixelFormat, (width, height): (u32, u32)) -> u32 {
    let rate = |it: &Fract| it.denominator().checked_div(it.numerator()).unwrap_or(0);
    // Its own `min` multiplies numbers that can be too large for that.
    let most = match camera.frame_intervals(code, width, height) {
        Ok(FrameIntervals::Discrete(all)) => all.iter().map(|it| rate(it.fract())).max(),
        Ok(FrameIntervals::Stepwise(it) | FrameIntervals::Continuous(it)) => Some(rate(it.min())),
        Err(_) => None,
    };
    most.unwrap_or(0).min(30)
}

/// A panic of `linuxvideo` ends this thread, which closes the camera too.
pub(crate) fn run(
    id: Option<&str>,
    sink: &Arc<Sink>,
    stopped: &Receiver<()>,
) -> Result<(), Failure> {
    let all = nodes();
    let node = all.iter().find(|it| Some(it.id.as_str()) == id);
    let node = node.or(all.first()).ok_or(Failure::Missing)?;
    film(&node.path, sink, stopped).map_err(|error| {
        if is_denied(&error) {
            Failure::Refused
        } else {
            Failure::Missing
        }
    })
}

fn film(path: &Path, sink: &Arc<Sink>, stopped: &Receiver<()>) -> io::Result<()> {
    let strange = || io::Error::from(io::ErrorKind::Unsupported);
    let camera = Camera::open(path)?;
    let (offers, codes): (Vec<_>, Vec<_>) = offers(&camera).into_iter().unzip();
    let at = best(&offers).ok_or_else(strange)?;
    let wanted = PixFormat::new(offers[at].size.0, offers[at].size.1, codes[at]);
    // A camera that another program uses is busy here, or when the stream starts.
    let camera = camera.video_capture(wanted)?;
    // Not every driver can. The pictures come at its own pace then.
    _ = camera.set_frame_interval(Fract::new(1, 30));
    // The driver may have taken something else.
    let taken = camera.format();
    let shape = Shape {
        kind: kind_of(taken.pixel_format().as_fourcc()).ok_or_else(strange)?,
        size: (taken.width() & !1, taken.height() & !1),
        stride: taken.bytes_per_line(),
    };
    if shape.size.0 == 0 || shape.size.1 == 0 {
        return Err(strange());
    }
    let mut stream = camera.into_stream()?;
    // Dropping the stream switches the camera off.
    while stopped.try_recv() != Err(TryRecvError::Disconnected) {
        match poll(&mut [PollFd::new(&stream, PollFlags::IN)], Some(&PAUSE)) {
            Ok(0) | Err(Errno::INTR) => continue,
            Ok(_) => {}
            Err(error) => return Err(error.into()),
        }
        // An error once the camera was pulled out.
        let picture = stream.dequeue(|bytes| {
            let is_whole = !bytes.is_error();
            Ok(is_whole.then(|| read(&bytes, shape)).flatten())
        })?;
        if let Some(picture) = picture {
            sink.take(picture.into());
        }
    }
    Ok(())
}
