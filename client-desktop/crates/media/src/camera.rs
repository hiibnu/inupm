//! The camera, by AVFoundation, and what macOS allows this application.

use std::sync::{Arc, Mutex, mpsc::Receiver};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{
    AnyThread, DefinedClass, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{AnyObject, Bool, NSObject, ProtocolObject},
};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput,
    AVCaptureOutput, AVCaptureSession, AVCaptureSessionPreset640x480,
    AVCaptureSessionPreset1280x720, AVCaptureVideoDataOutput,
    AVCaptureVideoDataOutputSampleBufferDelegate, AVMediaType, AVMediaTypeAudio, AVMediaTypeVideo,
};
use objc2_core_media::CMSampleBuffer;
use objc2_core_video::{
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use objc2_foundation::{NSDictionary, NSNumber, NSObjectProtocol, NSString};
use tokio::sync::oneshot;

use crate::{Device, Frame, capture::Sink};

/// What macOS asks people about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sense {
    Microphone,
    Camera,
}

impl Sense {
    fn media(self) -> Option<&'static AVMediaType> {
        // SAFETY: Constants of AVFoundation, there on every supported system.
        #[expect(unsafe_code, reason = "constants of the system")]
        unsafe {
            match self {
                Self::Microphone => AVMediaTypeAudio,
                Self::Camera => AVMediaTypeVideo,
            }
        }
    }
}

/// Whether macOS allows it. The first time it asks the person, and this waits for
/// the answer. The program ends if its `Info.plist` gives no reason.
pub(crate) async fn is_allowed(sense: Sense) -> bool {
    let Some(media) = sense.media() else {
        return false;
    };
    let answer = {
        // SAFETY: One of the two kinds that it takes.
        #[expect(unsafe_code, reason = "asks the system")]
        let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media) };
        if status != AVAuthorizationStatus::NotDetermined {
            return status == AVAuthorizationStatus::Authorized;
        }
        let (tell, answer) = oneshot::channel();
        let tell = Mutex::new(Some(tell));
        let handler = RcBlock::new(move |is_allowed: Bool| {
            let tell = tell.lock().ok().and_then(|mut it| it.take());
            if let Some(tell) = tell {
                // An error means that nobody waits any more.
                _ = tell.send(is_allowed.as_bool());
            }
        });
        // SAFETY: As above. The block is copied, and called once from any thread:
        // what it holds can be sent.
        #[expect(unsafe_code, reason = "asks the system")]
        unsafe {
            AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &handler);
        }
        answer
    };
    answer.await.unwrap_or(false)
}

/// Every camera, the usual one first. Opens none and asks for nothing.
pub(crate) fn all() -> Vec<Device> {
    let Some(media) = Sense::Camera.media() else {
        return Vec::new();
    };
    autoreleasepool(|_| {
        // SAFETY: Only reads. The way that replaces this one wants a list of all
        // kinds of cameras, and misses those that it does not name.
        #[expect(unsafe_code, reason = "asks the system")]
        #[expect(deprecated, reason = "see above")]
        let (found, usual) = unsafe {
            (
                AVCaptureDevice::devicesWithMediaType(media),
                AVCaptureDevice::defaultDeviceWithMediaType(media),
            )
        };
        let about = |it: &AVCaptureDevice| {
            // SAFETY: Only reads two names.
            #[expect(unsafe_code, reason = "asks the system")]
            let (id, name) = unsafe { (it.uniqueID(), it.localizedName()) };
            Device {
                id: id.to_string().into(),
                name: name.to_string().into(),
            }
        };
        let usual = usual.map(|it| about(&it));
        let mut all: Vec<_> = found.iter().map(|it| about(&it)).collect();
        all.sort_by_key(|it| Some(it) != usual.as_ref());
        all
    })
}

struct Ivars {
    sink: Arc<Sink>,
}

define_class!(
    // SAFETY: `NSObject` asks nothing of what is made from it, and there is no `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = Ivars]
    struct Eye;

    unsafe impl NSObjectProtocol for Eye {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Eye {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn captured(
            &self,
            _output: &AVCaptureOutput,
            sample: &CMSampleBuffer,
            _connection: &AVCaptureConnection,
        ) {
            // SAFETY: The sample is valid during this call, and the picture gets a
            // reference of its own.
            #[expect(unsafe_code, reason = "reads what the system gives")]
            let pixels = unsafe { sample.image_buffer() };
            if let Some(pixels) = pixels {
                self.ivars().sink.take(Frame { pixels });
            }
        }
    }
);

type Filming = (
    Retained<AVCaptureSession>,
    Retained<Eye>,
    DispatchRetained<DispatchQueue>,
);

/// Films until it is told to stop. Returns at once if there is no camera, or
/// another program does not let go of it.
pub(crate) fn run(id: Option<&str>, sink: &Arc<Sink>, stopped: &Receiver<()>) {
    let session = autoreleasepool(|_| film(id, sink));
    // The output does not keep the eye alive, so it stays here meanwhile.
    if let Some((session, _eye, queue)) = session {
        // An error, as nobody ever sends anything: the other end is gone.
        _ = stopped.recv();
        // SAFETY: On the thread that started it. It waits until the camera is off.
        #[expect(unsafe_code, reason = "tells the system")]
        autoreleasepool(|_| unsafe { session.stopRunning() });
        // A picture may still be on its way through the eye.
        queue.exec_sync(|| {});
    }
}

#[expect(unsafe_code, reason = "all of it is the camera of the system")]
fn film(id: Option<&str>, sink: &Arc<Sink>) -> Option<Filming> {
    let media = Sense::Camera.media()?;
    // SAFETY: Every object is used on this thread alone. What AVFoundation would
    // answer with an exception is asked for first: the preset, the input, and the
    // output. The format is one that every camera of macOS gives, and the queue
    // is serial, as it must be.
    unsafe {
        let device = id
            .and_then(|id| AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(id)))
            .or_else(|| AVCaptureDevice::defaultDeviceWithMediaType(media))?;
        let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device).ok()?;
        let session = AVCaptureSession::new();
        session.beginConfiguration();
        for preset in [
            AVCaptureSessionPreset1280x720,
            AVCaptureSessionPreset640x480,
        ] {
            if session.canSetSessionPreset(preset) {
                session.setSessionPreset(preset);
                break;
            }
        }
        if !session.canAddInput(&input) {
            return None;
        }
        session.addInput(&input);
        let output = AVCaptureVideoDataOutput::new();
        let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
        // Core Foundation and Foundation share their texts.
        let key: &NSString = &*std::ptr::from_ref(kCVPixelBufferPixelFormatTypeKey).cast();
        let settings = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[&*format]);
        output.setVideoSettings(Some(&settings));
        output.setAlwaysDiscardsLateVideoFrames(true);
        let eye = Eye::alloc().set_ivars(Ivars {
            sink: Arc::clone(sink),
        });
        let eye: Retained<Eye> = msg_send![super(eye), init];
        let queue = DispatchQueue::new("inupm-camera", None);
        output.setSampleBufferDelegate_queue(Some(ProtocolObject::from_ref(&*eye)), Some(&queue));
        if !session.canAddOutput(&output) {
            return None;
        }
        session.addOutput(&output);
        session.commitConfiguration();
        session.startRunning();
        session.isRunning().then_some((session, eye, queue))
    }
}
