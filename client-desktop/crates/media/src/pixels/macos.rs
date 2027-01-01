//! Pictures in the one format that both the encoder and `gpui::surface` take
//! without a copy: 420f, in memory that the graphics card reads too.

use std::ptr::NonNull;

use livekit::webrtc::{
    native::yuv_helper,
    video_frame::{BoxVideoBuffer, NV12Buffer, native::NativeBuffer},
};
use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFType};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane,
    CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight, CVPixelBufferGetHeightOfPlane,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, kCVReturnSuccess,
};

use super::{LONGEST_SIDE, Plane, fit};

/// One picture in the memory of the graphics card, in the format 420f that
/// `gpui::surface` draws without a copy.
#[derive(Clone)]
pub struct Frame {
    pub(crate) pixels: CFRetained<CVPixelBuffer>,
}

// SAFETY: Core Foundation counts references to it atomically, and nobody writes
// into the pixels after the frame was made.
#[expect(unsafe_code, reason = "the type is only not marked as sendable")]
unsafe impl Send for Frame {}
// SAFETY: As above. Everything that reads it takes it by a shared reference.
#[expect(unsafe_code, reason = "the type is only not marked as sendable")]
unsafe impl Sync for Frame {}

impl Frame {
    /// For `gpui::surface`. The one thing here that only macOS has.
    pub fn pixels(&self) -> CFRetained<CVPixelBuffer> {
        self.pixels.clone()
    }

    /// The same picture for the encoder.
    pub(crate) fn to_buffer(&self) -> NativeBuffer {
        let pixels = CFRetained::into_raw(self.pixels()).as_ptr().cast();
        // SAFETY: A valid picture, and the reference that was just taken out of
        // `CFRetained` goes over to the buffer.
        #[expect(unsafe_code, reason = "hands a picture of the system over")]
        unsafe {
            NativeBuffer::from_cv_pixel_buffer(pixels)
        }
    }

    /// Width and height in pixels.
    pub fn size(&self) -> (usize, usize) {
        let pixels = &self.pixels;
        (
            CVPixelBufferGetWidth(pixels),
            CVPixelBufferGetHeight(pixels),
        )
    }
}

/// A new picture that `paint` fills: brightness, then both colours by turns.
///
/// shortcut: takes new memory each time, a pool pays off if a profile shows it.
pub(crate) fn draw(
    (width, height): (u32, u32),
    paint: impl FnOnce(Plane<'_>, Plane<'_>),
) -> Option<Frame> {
    let shared = CFDictionary::<CFString, CFType>::empty();
    // SAFETY: A constant of Core Video that is there on every system it runs on.
    #[expect(unsafe_code, reason = "a constant of the system")]
    let key = unsafe { kCVPixelBufferIOSurfacePropertiesKey };
    let attributes = CFDictionary::<CFString, CFType>::from_slices(&[key], &[&shared]);
    let mut made = std::ptr::null_mut();
    // SAFETY: The attributes hold what their key asks for, and `made` is written
    // to only during the call.
    #[expect(unsafe_code, reason = "only the system makes such memory")]
    let result = unsafe {
        CVPixelBufferCreate(
            None,
            width as usize,
            height as usize,
            kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
            Some(attributes.as_opaque()),
            NonNull::from(&mut made),
        )
    };
    let made = NonNull::new(made).filter(|_| result == kCVReturnSuccess)?;
    // SAFETY: Core Video gives the new picture away with one reference.
    #[expect(unsafe_code, reason = "takes over what the system made")]
    let pixels = unsafe { CFRetained::from_raw(made) };
    // SAFETY: The lock is given back below. Nobody else has the picture yet, so
    // both slices are the only way to its memory, and they end before that.
    #[expect(unsafe_code, reason = "writes into memory of the system")]
    unsafe {
        let flags = CVPixelBufferLockFlags(0);
        if CVPixelBufferLockBaseAddress(&pixels, flags) != kCVReturnSuccess {
            return None;
        }
        if let (Some(light), Some(colours)) = (plane(&pixels, 0), plane(&pixels, 1)) {
            paint(light, colours);
        }
        CVPixelBufferUnlockBaseAddress(&pixels, flags);
    }
    Some(Frame { pixels })
}

/// # Safety
///
/// `pixels` must be locked, and each plane may be asked for once.
#[expect(unsafe_code, reason = "see the only caller")]
unsafe fn plane(pixels: &CVPixelBuffer, index: usize) -> Option<Plane<'_>> {
    let start = NonNull::new(CVPixelBufferGetBaseAddressOfPlane(pixels, index).cast::<u8>())?;
    let stride = CVPixelBufferGetBytesPerRowOfPlane(pixels, index);
    let length = stride * CVPixelBufferGetHeightOfPlane(pixels, index);
    // SAFETY: So long is the plane, and it stays while it is locked.
    let bytes = unsafe { std::slice::from_raw_parts_mut(start.as_ptr(), length) };
    Some(Plane { bytes, stride })
}

/// What was received. H.264 comes in the right format already. GPUI gives up the
/// whole window for a picture that it cannot draw, so none of those gets through.
/// The decoder has looked after the steps already.
pub(crate) fn received(buffer: &BoxVideoBuffer, _is_wide: bool) -> Option<Frame> {
    if buffer.width().max(buffer.height()) > LONGEST_SIDE {
        return None;
    }
    if let Some(native) = buffer.as_native() {
        let pixels = NonNull::new(native.get_cv_pixel_buffer().cast::<CVPixelBuffer>());
        if let Some(pixels) = pixels {
            // SAFETY: It lives as long as `buffer`, and here it gets a reference
            // of its own.
            #[expect(unsafe_code, reason = "a pointer from the library")]
            let pixels = unsafe { CFRetained::retain(pixels) };
            let format = CVPixelBufferGetPixelFormatType(&pixels);
            let is_right = format == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
            return is_right.then_some(Frame { pixels });
        }
    }
    let (width, height) = (buffer.width(), buffer.height());
    let planar = buffer.to_i420();
    draw((width, height), |light, colours| {
        let ((y, u, v), strides) = (planar.data(), planar.strides());
        let (stride_y, stride_uv) = (light.stride(), colours.stride());
        yuv_helper::i420_to_nv12(
            y,
            strides.0,
            u,
            strides.1,
            v,
            strides.2,
            light.bytes,
            stride_y,
            colours.bytes,
            stride_uv,
            width.cast_signed(),
            height.cast_signed(),
        );
        widen(light.bytes, colours.bytes);
    })
}

/// A picture of the screen, made smaller if it does not fit into `most`.
pub(crate) fn from_screen(
    bytes: &[u8],
    stride: u32,
    (width, height): (u32, u32),
    most: (u32, u32),
) -> Option<Frame> {
    // Odd sizes have no whole colours, so the last row or column goes.
    let (width, height) = (width & !1, height & !1);
    if width == 0 || height == 0 {
        return None;
    }
    let size = fit((width, height), most);
    if size == (width, height) {
        return draw(size, |light, colours| {
            let (stride_y, stride_uv) = (light.stride(), colours.stride());
            yuv_helper::argb_to_nv12(
                bytes,
                stride,
                light.bytes,
                stride_y,
                colours.bytes,
                stride_uv,
                width.cast_signed(),
                height.cast_signed(),
            );
            widen(light.bytes, colours.bytes);
        });
    }
    let mut whole = NV12Buffer::new(width, height);
    let (stride_y, stride_uv) = whole.strides();
    let (light, colours) = whole.data_mut();
    yuv_helper::argb_to_nv12(
        bytes,
        stride,
        light,
        stride_y,
        colours,
        stride_uv,
        width.cast_signed(),
        height.cast_signed(),
    );
    let small = whole.scale(size.0.cast_signed(), size.1.cast_signed());
    draw(size, |light, colours| {
        let ((y, uv), strides) = (small.data(), small.strides());
        copy(y, strides.0 as usize, &mut *light.bytes, light.stride);
        copy(uv, strides.1 as usize, &mut *colours.bytes, colours.stride);
        widen(light.bytes, colours.bytes);
    })
}

fn copy(from: &[u8], from_stride: usize, to: &mut [u8], to_stride: usize) {
    let length = from_stride.min(to_stride);
    for (from, to) in from.chunks(from_stride).zip(to.chunks_mut(to_stride)) {
        let length = length.min(from.len()).min(to.len());
        to[..length].copy_from_slice(&from[..length]);
    }
}

/// libyuv keeps to 16 to 235 as television does, and 420f uses all 256 steps.
fn widen(light: &mut [u8], colours: &mut [u8]) {
    const LIGHT: [u8; 256] = steps(16, 219, 0);
    const COLOURS: [u8; 256] = steps(128, 224, 128);
    for byte in light {
        *byte = LIGHT[usize::from(*byte)];
    }
    for byte in colours {
        *byte = COLOURS[usize::from(*byte)];
    }
}

const fn steps(middle: i32, range: i32, new_middle: i32) -> [u8; 256] {
    let mut table = [0; 256];
    let mut at = 0;
    while at < 256 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_possible_wrap,
            clippy::cast_sign_loss,
            reason = "from 0 to 255 on both sides"
        )]
        {
            let wide = (at as i32 - middle) * 255 / range + new_middle;
            table[at] = if wide < 0 {
                0
            } else if wide > 255 {
                255
            } else {
                wide as u8
            };
        }
        at += 1;
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_screen_is_made_smaller_and_keeps_its_shape() {
        let most = (1920, 1080);
        let white = vec![255; 2560 * 1440 * 4];
        let frame = from_screen(&white, 2560 * 4, (2560, 1440), most).expect("a picture");
        assert_eq!(frame.size(), (1920, 1080));
        let small = vec![0; 101 * 51 * 4];
        let frame = from_screen(&small, 101 * 4, (101, 51), most).expect("a picture");
        assert_eq!(frame.size(), (100, 50));
    }

    /// What someone sends with another program.
    #[test]
    fn strange_pictures_never_reach_the_window() {
        use livekit::webrtc::prelude::I420Buffer;
        use objc2_core_video::kCVPixelFormatType_32BGRA;

        for (width, height) in [(1, 1), (2, 1), (321, 181), (4096, 2), (3, 4096)] {
            let planar: BoxVideoBuffer = Box::new(I420Buffer::new(width, height));
            let frame = received(&planar, true).expect("a picture");
            let format = CVPixelBufferGetPixelFormatType(&frame.pixels);
            assert_eq!(frame.size(), (width as usize, height as usize));
            assert_eq!(format, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
        }
        let planar: BoxVideoBuffer = Box::new(I420Buffer::new(16386, 2));
        assert!(
            received(&planar, true).is_none(),
            "Metal takes no such texture"
        );

        let mut made = std::ptr::null_mut();
        // SAFETY: `made` is written to only during the call, and its one reference
        // goes over to the buffer.
        #[expect(unsafe_code, reason = "makes a picture in another format")]
        let native = unsafe {
            let to = NonNull::from(&mut made);
            CVPixelBufferCreate(None, 64, 64, kCVPixelFormatType_32BGRA, None, to);
            NativeBuffer::from_cv_pixel_buffer(made.cast())
        };
        let native: BoxVideoBuffer = Box::new(native);
        assert!(
            received(&native, true).is_none(),
            "GPUI draws nothing of the window then"
        );
    }

    /// Whatever is sent, received, and drawn lets go of its picture.
    #[test]
    fn every_reference_to_a_picture_is_given_back() {
        let frame = draw((64, 64), |_, _| {}).expect("a picture");
        assert_eq!(frame.pixels.retain_count(), 1);
        for _ in 0..3 {
            let buffer: BoxVideoBuffer = Box::new(frame.to_buffer());
            let seen = received(&buffer, true).expect("a picture");
            assert_eq!(frame.pixels.retain_count(), 3);
            drop(buffer);
            assert_eq!(seen.pixels.retain_count(), 2);
        }
        assert_eq!(frame.pixels.retain_count(), 1);
    }

    #[test]
    fn black_and_white_use_every_step() {
        let mut light = [16, 235, 0];
        let mut colours = [128, 240];
        widen(&mut light, &mut colours);
        assert_eq!((light, colours), ([0, 255, 0], [128, 255]));
    }
}
