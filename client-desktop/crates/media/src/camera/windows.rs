//! The camera, by Media Foundation, and what Windows allows this application. Media
//! Foundation turns every format of a camera into NV12 by itself, also JPEG.

use std::{
    mem::transmute,
    ptr, slice,
    sync::{
        Arc, OnceLock,
        mpsc::{self, Receiver, RecvTimeoutError, TryRecvError},
    },
    time::Duration,
};

use windows::{
    Security::Authorization::AppCapabilityAccess::{AppCapability, AppCapabilityAccessStatus},
    Win32::{
        Foundation::{E_ACCESSDENIED, E_POINTER},
        Media::MediaFoundation::{
            IMFActivate, IMFAttributes, IMFMediaSource, IMFMediaType, IMFSample, IMFSourceReader,
            IMFSourceReaderCallback, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
            MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_E_INVALIDMEDIATYPE,
            MF_E_NOT_FOUND, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
            MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_MT_VIDEO_NOMINAL_RANGE,
            MF_MT_YUV_MATRIX, MF_SOURCE_READER_ASYNC_CALLBACK,
            MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
            MF_SOURCE_READER_FLAG, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED,
            MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MF_VERSION, MFMediaType_Video,
            MFNominalRange_16_235, MFSTARTUP_LITE, MFVideoFormat_MJPG, MFVideoFormat_NV12,
            MFVideoInterlace_Progressive, MFVideoTransferMatrix_BT601,
        },
        System::{
            Com::CoTaskMemFree,
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        },
    },
    core::{Error, GUID, HRESULT, HSTRING, PCWSTR, PWSTR, Ref, Result, s, w},
};

use super::{
    Sense,
    offers::{self, Kind, Offer},
};
use crate::{Device, capture::Sink, publish::Failure, sound::windows::has_com};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0.cast_unsigned();
/// How long the camera stays on at most after nobody wants it any more.
const LOOK: Duration = Duration::from_millis(50);

/// Never asks the person. Before Windows 10 1903 nobody can tell, and then opening
/// the camera does.
pub(crate) async fn is_allowed(sense: Sense) -> bool {
    let name = match sense {
        Sense::Microphone => "microphone",
        Sense::Camera => "webcam",
    };
    let ask = move || {
        let status = AppCapability::Create(&HSTRING::from(name)).and_then(|it| it.CheckAccess());
        !matches!(
            status,
            Ok(AppCapabilityAccessStatus::DeniedByUser | AppCapabilityAccessStatus::DeniedBySystem)
        )
    };
    tokio::task::spawn_blocking(ask).await.unwrap_or(true)
}

/// What Windows gives for the name of any function.
type Found = unsafe extern "system" fn() -> isize;
type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT;
type CreateMediaType = unsafe extern "system" fn(*mut Option<IMFMediaType>) -> HRESULT;
type EnumDeviceSources = unsafe extern "system" fn(
    Ref<IMFAttributes>,
    *mut *mut Option<IMFActivate>,
    *mut u32,
) -> HRESULT;
type CreateReader = unsafe extern "system" fn(
    Ref<IMFMediaSource>,
    Ref<IMFAttributes>,
    *mut Option<IMFSourceReader>,
) -> HRESULT;

/// Windows N has no Media Foundation, and does not even start an application that
/// imports it. So its functions are looked up when they are needed.
struct Foundation {
    create_attributes: CreateAttributes,
    create_media_type: CreateMediaType,
    enum_device_sources: EnumDeviceSources,
    create_reader: CreateReader,
}

impl Foundation {
    /// Stays started until the application ends: cameras are listed every few
    /// seconds, and starting it takes longer than that.
    fn get() -> Option<&'static Self> {
        static STARTED: OnceLock<Option<Foundation>> = OnceLock::new();
        STARTED.get_or_init(Self::start).as_ref()
    }

    fn start() -> Option<Self> {
        if !has_com() {
            return None;
        }
        // SAFETY: The libraries of the system, which are never unloaded, and their
        // functions with the types that `mfapi.h`, `mfidl.h`, and `mfreadwrite.h`
        // give them. An interface is one pointer, and `None` is null.
        #[expect(unsafe_code, reason = "loads functions of the system")]
        unsafe {
            let load = |name: PCWSTR| LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok();
            let (platform, devices) = (load(w!("mfplat.dll"))?, load(w!("mf.dll"))?);
            let reader = load(w!("mfreadwrite.dll"))?;
            let found = Self {
                create_attributes: transmute::<Found, CreateAttributes>(GetProcAddress(
                    platform,
                    s!("MFCreateAttributes"),
                )?),
                create_media_type: transmute::<Found, CreateMediaType>(GetProcAddress(
                    platform,
                    s!("MFCreateMediaType"),
                )?),
                enum_device_sources: transmute::<Found, EnumDeviceSources>(GetProcAddress(
                    devices,
                    s!("MFEnumDeviceSources"),
                )?),
                create_reader: transmute::<Found, CreateReader>(GetProcAddress(
                    reader,
                    s!("MFCreateSourceReaderFromMediaSource"),
                )?),
            };
            let startup = GetProcAddress(platform, s!("MFStartup"))?;
            let startup = transmute::<Found, Startup>(startup);
            startup(MF_VERSION, MFSTARTUP_LITE).is_ok().then_some(found)
        }
    }

    fn attributes(&self, size: u32) -> Result<IMFAttributes> {
        let mut made = None;
        // SAFETY: Writes one interface to where there is room for it.
        #[expect(unsafe_code, reason = "calls the system")]
        unsafe { (self.create_attributes)(&raw mut made, size) }.ok()?;
        made.ok_or_else(|| E_POINTER.into())
    }

    fn media_type(&self) -> Result<IMFMediaType> {
        let mut made = None;
        // SAFETY: Writes one interface to where there is room for it.
        #[expect(unsafe_code, reason = "calls the system")]
        unsafe { (self.create_media_type)(&raw mut made) }.ok()?;
        made.ok_or_else(|| E_POINTER.into())
    }

    /// Every camera, and none of them is opened.
    fn cameras(&self) -> Result<Vec<IMFActivate>> {
        let wanted = self.attributes(1)?;
        let (mut list, mut count) = (ptr::null_mut(), 0);
        // SAFETY: The list has `count` entries. Each is read once, which takes over its
        // reference, and then only the memory of the list is given back.
        #[expect(unsafe_code, reason = "calls the system")]
        unsafe {
            wanted.SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )?;
            (self.enum_device_sources)(Ref::from(&wanted), &raw mut list, &raw mut count).ok()?;
            if list.is_null() {
                return Ok(Vec::new());
            }
            let all = (0..count as usize).filter_map(|at| list.add(at).read());
            let all = all.collect();
            CoTaskMemFree(Some(list.cast_const().cast()));
            Ok(all)
        }
    }

    fn reader(&self, source: &IMFMediaSource, options: &IMFAttributes) -> Result<IMFSourceReader> {
        let mut made = None;
        // SAFETY: Both stay valid during the call, and there is room for the answer.
        #[expect(unsafe_code, reason = "calls the system")]
        unsafe { (self.create_reader)(Ref::from(source), Ref::from(options), &raw mut made) }
            .ok()?;
        made.ok_or_else(|| E_POINTER.into())
    }
}

fn text(of: &IMFActivate, key: &GUID) -> Option<String> {
    let (mut text, mut length) = (PWSTR::null(), 0);
    // SAFETY: The text ends with a zero, and is copied before it is given back.
    #[expect(unsafe_code, reason = "asks the system")]
    unsafe {
        of.GetAllocatedString(key, &raw mut text, &raw mut length)
            .ok()?;
        let copy = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        copy
    }
}

fn id(of: &IMFActivate) -> Option<String> {
    text(of, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)
}

/// Windows knows no usual camera, so its own order stays.
pub(crate) fn all() -> Vec<Device> {
    let all = Foundation::get().and_then(|it| it.cameras().ok());
    let device = |it: &IMFActivate| {
        Some(Device {
            id: id(it)?.into(),
            name: text(it, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)?.into(),
        })
    };
    all.iter().flatten().filter_map(device).collect()
}

use eye::Eye;

#[expect(
    unsafe_code,
    clippy::inline_always,
    clippy::ref_as_ptr,
    reason = "what `implement` writes"
)]
mod eye {
    use std::sync::mpsc::Sender;

    use windows::{
        Win32::Media::MediaFoundation::{
            IMFMediaEvent, IMFSample, IMFSourceReaderCallback, IMFSourceReaderCallback_Impl,
        },
        core::{HRESULT, Ref, Result, implement},
    };

    pub type Seen = (HRESULT, u32, Option<IMFSample>);

    /// Is called on threads of Media Foundation, whose samples may be used on any. At
    /// most one is on its way, as the next is only asked for after it.
    #[implement(IMFSourceReaderCallback)]
    pub struct Eye {
        pub seen: Sender<Seen>,
    }

    impl IMFSourceReaderCallback_Impl for Eye_Impl {
        fn OnReadSample(
            &self,
            status: HRESULT,
            _stream: u32,
            flags: u32,
            _time: i64,
            sample: Ref<IMFSample>,
        ) -> Result<()> {
            // An error means that nobody films any more.
            _ = self.seen.send((status, flags, sample.cloned()));
            Ok(())
        }

        fn OnFlush(&self, _stream: u32) -> Result<()> {
            Ok(())
        }

        fn OnEvent(&self, _stream: u32, _event: Ref<IMFMediaEvent>) -> Result<()> {
            Ok(())
        }
    }
}

/// Switches the camera off, however filming ends.
struct Source(IMFMediaSource);

impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: May be called at any time. An error means that it is off already.
        #[expect(unsafe_code, reason = "tells the system")]
        unsafe {
            _ = self.0.Shutdown();
        }
    }
}

pub(crate) fn run(
    id: Option<&str>,
    sink: &Arc<Sink>,
    stopped: &Receiver<()>,
) -> std::result::Result<(), Failure> {
    let foundation = Foundation::get().ok_or(Failure::Missing)?;
    film(foundation, id, sink, stopped).map_err(|error| {
        // The switch for cameras in the settings, where `is_allowed` did not know.
        if error.code() == E_ACCESSDENIED {
            Failure::Refused
        } else {
            Failure::Missing
        }
    })
}

fn film(
    foundation: &Foundation,
    wanted: Option<&str>,
    sink: &Arc<Sink>,
    stopped: &Receiver<()>,
) -> Result<()> {
    let all = foundation.cameras()?;
    let chosen = wanted.and_then(|wanted| all.iter().find(|it| id(it).as_deref() == Some(wanted)));
    let chosen = chosen.or(all.first()).ok_or(Error::from(MF_E_NOT_FOUND))?;
    // SAFETY: It makes a media source, as it came from the list of those.
    #[expect(unsafe_code, reason = "opens the camera")]
    let source = Source(unsafe { chosen.ActivateObject()? });
    let (seen, pictures) = mpsc::channel();
    // Goes before the source, which it still uses.
    let reader = open(foundation, &source.0, &Eye { seen }.into())?;
    let mut shape = shape(&reader)?;
    ask(&reader)?;
    loop {
        let seen = pictures.recv_timeout(LOOK);
        if stopped.try_recv() == Err(TryRecvError::Disconnected) {
            return Ok(());
        }
        let (status, flags, sample) = match seen {
            Ok(seen) => seen,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        // It was unplugged, or another program has it.
        status.ok()?;
        let has = |flag: MF_SOURCE_READER_FLAG| flags & flag.0.cast_unsigned() != 0;
        if has(MF_SOURCE_READERF_ERROR) || has(MF_SOURCE_READERF_ENDOFSTREAM) {
            return Ok(());
        }
        if has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
            shape = self::shape(&reader)?;
        }
        // Without one there is a gap, and it goes on.
        if let Some(sample) = sample {
            show(&sample, shape, sink)?;
        }
        ask(&reader)?;
    }
}

/// Returns at once, and the picture comes to the [`Eye`].
fn ask(reader: &IMFSourceReader) -> Result<()> {
    // SAFETY: With a callback it takes no room for answers.
    #[expect(unsafe_code, reason = "asks the system")]
    unsafe {
        reader.ReadSample(VIDEO, 0, None, None, None, None)
    }
}

fn open(
    foundation: &Foundation,
    source: &IMFMediaSource,
    eye: &IMFSourceReaderCallback,
) -> Result<IMFSourceReader> {
    let options = foundation.attributes(2)?;
    // SAFETY: Every key gets a value of its type.
    #[expect(unsafe_code, reason = "tells the system")]
    unsafe {
        options.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        options.SetUnknown(&MF_SOURCE_READER_ASYNC_CALLBACK, eye)?;
    }
    let reader = foundation.reader(source, &options)?;
    let native = best(&reader)?;
    let output = foundation.media_type()?;
    // SAFETY: As above, and the reader takes both types as they are.
    #[expect(unsafe_code, reason = "tells the system")]
    unsafe {
        reader.SetCurrentMediaType(VIDEO, None, &native)?;
        output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        output.SetUINT64(&MF_MT_FRAME_SIZE, native.GetUINT64(&MF_MT_FRAME_SIZE)?)?;
        if let Ok(rate) = native.GetUINT64(&MF_MT_FRAME_RATE) {
            output.SetUINT64(&MF_MT_FRAME_RATE, rate)?;
        }
        let progressive = MFVideoInterlace_Progressive.0.cast_unsigned();
        output.SetUINT32(&MF_MT_INTERLACE_MODE, progressive)?;
        // The colours that everyone in a call expects. A camera whose driver does not
        // turn them into these is better with its own than off.
        let range = MFNominalRange_16_235.0.cast_unsigned();
        output.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, range)?;
        let matrix = MFVideoTransferMatrix_BT601.0.cast_unsigned();
        output.SetUINT32(&MF_MT_YUV_MATRIX, matrix)?;
        if reader.SetCurrentMediaType(VIDEO, None, &output).is_err() {
            output.DeleteItem(&MF_MT_VIDEO_NOMINAL_RANGE)?;
            output.DeleteItem(&MF_MT_YUV_MATRIX)?;
            reader.SetCurrentMediaType(VIDEO, None, &output)?;
        }
    }
    Ok(reader)
}

/// What the camera itself is to send.
fn best(reader: &IMFSourceReader) -> Result<IMFMediaType> {
    let mut all = Vec::new();
    // SAFETY: Only reads. An error is the end of the list.
    #[expect(unsafe_code, reason = "asks the system")]
    unsafe {
        while let Ok(at) = u32::try_from(all.len())
            && let Ok(native) = reader.GetNativeMediaType(VIDEO, at)
        {
            let rate = halves(native.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
            let offer = Offer {
                // One without a size is never the best.
                size: halves(native.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0)),
                rate: rate.0 / rate.1.max(1),
                kind: match native.GetGUID(&MF_MT_SUBTYPE) {
                    Ok(it) if it == MFVideoFormat_NV12 => Kind::Nv12,
                    Ok(it) if it == MFVideoFormat_MJPG => Kind::Jpeg,
                    _ => Kind::Other,
                },
            };
            all.push((offer, native));
        }
    }
    let offers: Vec<_> = all.iter().map(|(offer, _)| *offer).collect();
    let best = offers::best(&offers).map(|at| all.swap_remove(at).1);
    best.ok_or_else(|| MF_E_INVALIDMEDIATYPE.into())
}

/// Media Foundation puts two numbers into one: width and height, or a fraction.
fn halves(both: u64) -> (u32, u32) {
    let [a, b, c, d, rest @ ..] = both.to_be_bytes();
    (u32::from_be_bytes([a, b, c, d]), u32::from_be_bytes(rest))
}

/// How the pictures lie in the memory.
#[derive(Clone, Copy)]
struct Shape {
    size: (u32, u32),
    stride: u32,
}

fn shape(reader: &IMFSourceReader) -> Result<Shape> {
    // SAFETY: Only reads.
    #[expect(unsafe_code, reason = "asks the system")]
    unsafe {
        let now = reader.GetCurrentMediaType(VIDEO)?;
        let size = halves(now.GetUINT64(&MF_MT_FRAME_SIZE)?);
        let stride = now.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(0);
        Ok(Shape {
            size,
            stride: stride.max(size.0),
        })
    }
}

fn show(sample: &IMFSample, shape: Shape, sink: &Arc<Sink>) -> Result<()> {
    let (mut start, mut length) = (ptr::null_mut(), 0);
    // SAFETY: Between locking and unlocking there are `length` bytes that nobody
    // changes. `Lock` gives them without gaps, also of a picture that the graphics card
    // keeps in longer rows: then it makes a copy.
    #[expect(unsafe_code, reason = "reads what the system gives")]
    let picture = unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        buffer.Lock(&raw mut start, None, Some(&raw mut length))?;
        let picture = (!start.is_null()).then(|| {
            let bytes = slice::from_raw_parts(start, length as usize);
            offers::from_nv12(bytes, shape.stride, shape.size)
        });
        buffer.Unlock()?;
        picture.flatten()
    };
    if let Some(picture) = picture {
        sink.take(picture.into());
    }
    Ok(())
}
