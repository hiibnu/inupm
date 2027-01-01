//! Pictures in the format of each system. On macOS that is memory of the graphics
//! card, elsewhere a buffer of WebRTC. macOS tests the other one too.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(not(target_os = "macos"), test))]
mod portable;

#[cfg(target_os = "macos")]
pub use macos::Frame;
#[cfg(target_os = "macos")]
pub(crate) use macos::{draw, from_screen, received};
#[cfg(not(target_os = "macos"))]
pub use portable::Frame;
#[cfg(any(target_os = "linux", test))]
pub(crate) use portable::{COLOURS, LIGHT};
#[cfg(not(target_os = "macos"))]
pub(crate) use portable::{draw, from_screen, received};

/// No side is longer in a call, and Metal takes no texture above 16384.
const LONGEST_SIDE: u32 = 8192;

/// One plane of a picture and how many bytes one row of it has.
pub(crate) struct Plane<'a> {
    pub bytes: &'a mut [u8],
    pub stride: usize,
}

#[cfg(target_os = "macos")]
impl Plane<'_> {
    fn stride(&self) -> u32 {
        u32::try_from(self.stride).unwrap_or(u32::MAX)
    }
}

/// The largest even size with the same shape that fits, never a larger one.
fn fit((width, height): (u32, u32), most: (u32, u32)) -> (u32, u32) {
    if width <= most.0 && height <= most.1 {
        return (width, height);
    }
    let (w, h) = (u64::from(width), u64::from(height));
    let (most_w, most_h) = (u64::from(most.0), u64::from(most.1));
    let (w, h) = if w * most_h > h * most_w {
        (most_w, h * most_w / w)
    } else {
        (w * most_h / h, most_h)
    };
    let even = |it: u64| u32::try_from(it).unwrap_or(2).max(2) & !1;
    (even(w), even(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_does_not_fit_keeps_its_shape() {
        let most = (1920, 1080);
        assert_eq!(fit((3456, 2234), most), (1670, 1080));
        assert_eq!(fit((5120, 1440), most), (1920, 540));
        assert_eq!(fit((800, 600), most), (800, 600));
    }
}
