//! Pictures as WebRTC has them: planar, and from 16 to 235 as television does. Only
//! those of Macs come with all 256 steps.

use std::sync::Arc;

use livekit::webrtc::{
    native::yuv_helper,
    prelude::{BoxVideoBuffer, I420Buffer, NV12Buffer, VideoBuffer},
};

use super::{LONGEST_SIDE, Plane, fit};

/// One picture in the memory of this process. [`Self::bgra`] makes it ready for
/// drawing.
#[derive(Clone)]
pub struct Frame {
    /// An `I420Buffer`, which is what the encoder wants.
    pub(crate) buffer: Arc<dyn VideoBuffer>,
    /// Whether it uses all 256 steps. Nothing made here does.
    is_wide: bool,
}

impl Frame {
    /// The same picture for the encoder.
    pub(crate) fn to_buffer(&self) -> Arc<dyn VideoBuffer> {
        Arc::clone(&self.buffer)
    }

    /// Width and height in pixels.
    pub fn size(&self) -> (usize, usize) {
        (self.buffer.width() as usize, self.buffer.height() as usize)
    }

    /// Width, height, and the pixels without gaps: blue, green, red, and alpha,
    /// one byte each. Made smaller if it does not fit into `most`. It takes
    /// milliseconds, so never on the thread that draws.
    pub fn bgra(&self, most: (u32, u32)) -> (u32, u32, Vec<u8>) {
        // Only another reference to the same picture.
        let mut planar = self.buffer.to_i420();
        let whole = (self.buffer.width(), self.buffer.height());
        let (width, height) = fit(whole, most);
        if (width, height) != whole {
            planar = planar.scale(width.cast_signed(), height.cast_signed());
        }
        if self.is_wide {
            planar = narrow(&planar);
        }
        let mut bytes = vec![0; width as usize * height as usize * 4];
        let ((y, u, v), strides) = (planar.data(), planar.strides());
        // libyuv names the bytes of a number from the top, so this is BGRA.
        yuv_helper::i420_to_argb(
            y,
            strides.0,
            u,
            strides.1,
            v,
            strides.2,
            &mut bytes,
            width * 4,
            width.cast_signed(),
            height.cast_signed(),
        );
        (width, height, bytes)
    }
}

impl From<I420Buffer> for Frame {
    fn from(picture: I420Buffer) -> Self {
        Self {
            buffer: Arc::new(picture),
            is_wide: false,
        }
    }
}

/// A new picture that `paint` fills: brightness, then both colours by turns.
pub(crate) fn draw(
    (width, height): (u32, u32),
    paint: impl FnOnce(Plane<'_>, Plane<'_>),
) -> Option<Frame> {
    if width == 0 || height == 0 {
        return None;
    }
    let mut picture = NV12Buffer::new(width, height);
    let strides = picture.strides();
    let (light, colours) = picture.data_mut();
    let plane = |bytes, stride: u32| Plane {
        bytes,
        stride: stride as usize,
    };
    paint(plane(light, strides.0), plane(colours, strides.1));
    let picture: &dyn VideoBuffer = &picture;
    Some(picture.to_i420().into())
}

/// From all 256 steps to those of a narrow picture.
pub(crate) const LIGHT: [u8; 256] = steps(0, 219, 16);
pub(crate) const COLOURS: [u8; 256] = steps(128, 224, 128);

/// A copy, as the picture itself belongs to others too.
fn narrow(wide: &I420Buffer) -> I420Buffer {
    let strides = wide.strides();
    let mut narrow =
        I420Buffer::with_strides(wide.width(), wide.height(), strides.0, strides.1, strides.2);
    let (from, to) = (wide.data(), narrow.data_mut());
    for (from, to, table) in [
        (from.0, to.0, &LIGHT),
        (from.1, to.1, &COLOURS),
        (from.2, to.2, &COLOURS),
    ] {
        for (from, to) in from.iter().zip(to) {
            *to = table[usize::from(*from)];
        }
    }
    narrow
}

/// From all 256 steps to `range` of them.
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
            table[at] = ((at as i32 - middle) * range / 255 + new_middle) as u8;
        }
        at += 1;
    }
    table
}

/// What was received. Nobody here trusts the size that someone else sends.
pub(crate) fn received(buffer: &BoxVideoBuffer, is_wide: bool) -> Option<Frame> {
    let (width, height) = (buffer.width(), buffer.height());
    let is_right = width.min(height) > 0 && width.max(height) <= LONGEST_SIDE;
    is_right.then(|| Frame {
        is_wide,
        ..buffer.to_i420().into()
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
    let mut picture = I420Buffer::new(width, height);
    let strides = picture.strides();
    let (y, u, v) = picture.data_mut();
    yuv_helper::argb_to_i420(
        bytes,
        stride,
        y,
        strides.0,
        u,
        strides.1,
        v,
        strides.2,
        width.cast_signed(),
        height.cast_signed(),
    );
    let size = fit((width, height), most);
    if size != (width, height) {
        picture = picture.scale(size.0.cast_signed(), size.1.cast_signed());
    }
    Some(picture.into())
}

#[cfg(test)]
mod tests {
    use livekit::webrtc::prelude::VideoBufferType;

    use super::*;

    const MOST: (u32, u32) = (1920, 1080);

    fn is_near(seen: &[u8], wanted: [u8; 4]) -> bool {
        let mut pairs = seen.iter().zip(wanted);
        pairs.all(|(seen, wanted)| seen.abs_diff(wanted) <= 5)
    }

    #[test]
    fn a_screen_keeps_its_colours_and_its_shape() {
        // Rows of a screen can be longer than what is on them.
        let (width, height, stride) = (64, 32, 80 * 4);
        for colour in [
            [255, 255, 255, 255],
            [0, 0, 0, 255],
            [0, 0, 255, 255],
            [255, 0, 0, 255],
        ] {
            let mut bytes = vec![90; stride * height];
            for row in bytes.chunks_mut(stride) {
                row[..width * 4].as_chunks_mut().0.fill(colour);
            }
            let frame = from_screen(&bytes, 320, (64, 32), MOST).expect("a picture");
            assert_eq!(frame.size(), (64, 32));
            let (width, height, seen) = frame.bgra(MOST);
            assert_eq!((width, height, seen.len()), (64, 32, 64 * 32 * 4));
            for at in [0, 63, 64 * 32 - 1] {
                let pixel = &seen[at * 4..][..4];
                assert!(is_near(pixel, colour), "{pixel:?} for {colour:?}");
            }
        }

        let white = vec![255; 2560 * 1440 * 4];
        let frame = from_screen(&white, 2560 * 4, (2560, 1440), MOST).expect("a picture");
        assert_eq!(frame.size(), (1920, 1080));
        let (width, height, seen) = frame.bgra((640, 640));
        assert_eq!((width, height, seen.len()), (640, 360, 640 * 360 * 4));
        assert!(is_near(&seen[seen.len() - 4..], [255; 4]));
        let small = vec![0; 101 * 51 * 4];
        let frame = from_screen(&small, 101 * 4, (101, 51), MOST).expect("a picture");
        assert_eq!(frame.size(), (100, 50));
        assert!(from_screen(&small, 4, (1, 1), MOST).is_none());
    }

    #[test]
    fn what_is_painted_is_what_is_seen() {
        let frame = draw((64, 32), |light, colours| {
            for row in light.bytes.chunks_mut(light.stride) {
                row[..32].fill(16);
                row[32..].fill(235);
            }
            colours.bytes.fill(128);
        });
        let frame = frame.expect("a picture");
        assert_eq!(frame.to_buffer().buffer_type(), VideoBufferType::I420);
        let (.., seen) = frame.bgra(MOST);
        assert!(is_near(&seen, [0, 0, 0, 255]));
        assert!(is_near(&seen[63 * 4..], [255; 4]));
        assert!(draw((0, 32), |_, _| {}).is_none());
    }

    /// What someone sends with another program.
    #[test]
    fn strange_pictures_are_drawn_or_dropped() {
        for (width, height) in [(1, 1), (2, 1), (321, 181), (4096, 2), (3, 4096)] {
            let buffer: BoxVideoBuffer = Box::new(I420Buffer::new_black(width, height));
            let frame = received(&buffer, false).expect("a picture");
            assert_eq!(frame.size(), (width as usize, height as usize));
            let (width, height, seen) = frame.bgra(MOST);
            assert!(width <= MOST.0 && height <= MOST.1);
            assert_eq!(seen.len(), width as usize * height as usize * 4);
            assert!(is_near(&seen, [0, 0, 0, 255]));
        }
        let buffer: BoxVideoBuffer = Box::new(I420Buffer::new_black(16386, 2));
        assert!(received(&buffer, false).is_none());
    }

    /// Light grey on white is gone if those of a Mac are taken for narrow ones.
    #[test]
    fn a_picture_of_a_mac_keeps_its_greys() {
        for (is_wide, light, wanted) in [
            (true, 0, 0),
            (true, 64, 64),
            (true, 245, 245),
            (true, 255, 255),
            (false, 16, 0),
            (false, 235, 255),
        ] {
            let mut picture = I420Buffer::new_black(4, 2);
            picture.data_mut().0.fill(light);
            let buffer: BoxVideoBuffer = Box::new(picture);
            let frame = received(&buffer, is_wide).expect("a picture");
            let (.., seen) = frame.bgra(MOST);
            assert!(is_near(&seen, [wanted, wanted, wanted, 255]), "{seen:?}");
            // The picture of the others stays as it is.
            assert_eq!(buffer.to_i420().data().0[0], light);
        }
    }
}
