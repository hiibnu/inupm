//! Which of its formats a camera films in, and how its pictures are read.
//! Nothing here asks the system, so that every system tests it.

use livekit::webrtc::{native::yuv_helper, prelude::I420Buffer};

/// Those that need the least work first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Nv12,
    Other,
    Jpeg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Offer {
    pub size: (u32, u32),
    /// Pictures a second, 0 if the camera does not say.
    pub rate: u32,
    pub kind: Kind,
}

/// The place of the one that is nearest to 1280x720 and not slow. Over USB 2 many
/// cameras send large pictures at 30 a second only as JPEG.
pub(super) fn best(offers: &[Offer]) -> Option<usize> {
    let rank = |it: &Offer| {
        let away = (it.size.0.abs_diff(1280)).saturating_add(it.size.1.abs_diff(720));
        let too_slow_or_fast = match it.rate {
            24..=31 => 0,
            32.. => 100,
            _ => 2000,
        };
        (away.saturating_add(too_slow_or_fast), it.kind)
    };
    let all = offers.iter().enumerate();
    let real = all.filter(|(_, it)| it.size.0 > 1 && it.size.1 > 1);
    real.min_by_key(|(_, it)| rank(it)).map(|(at, _)| at)
}

/// A copy of a picture whose colours follow right after its brightness. An odd size
/// loses its last row or column. `None` if `bytes` is too short for it.
pub(super) fn from_nv12(
    bytes: &[u8],
    stride: u32,
    (width, height): (u32, u32),
) -> Option<I420Buffer> {
    let (row, rows) = (stride as usize, height as usize);
    let (light, colours) = bytes.split_at_checked(row.checked_mul(rows)?)?;
    let (width, height) = (width & !1, height & !1);
    let is_whole = colours.len() >= row * (height as usize / 2);
    if width == 0 || height == 0 || stride < width || !is_whole {
        return None;
    }
    let size = (i32::try_from(width).ok()?, i32::try_from(height).ok()?);
    let mut picture = I420Buffer::new(width, height);
    let strides = picture.strides();
    let (y, u, v) = picture.data_mut();
    yuv_helper::nv12_to_i420(
        light, stride, colours, stride, y, strides.0, u, strides.1, v, strides.2, size.0, size.1,
    );
    Some(picture)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(width: u32, height: u32, rate: u32, kind: Kind) -> Offer {
        Offer {
            size: (width, height),
            rate,
            kind,
        }
    }

    #[test]
    fn a_camera_films_fluently_before_it_films_large() {
        use Kind::{Jpeg, Nv12, Other};

        let slow = offer(1280, 720, 10, Other);
        let small = offer(640, 480, 30, Other);
        let jpeg = offer(1280, 720, 30, Jpeg);
        let nv12 = offer(1280, 720, 29, Nv12);
        let fast = offer(1280, 720, 60, Nv12);
        let large = offer(3840, 2160, 30, Nv12);
        assert_eq!(best(&[slow, small, jpeg, large]), Some(2));
        assert_eq!(best(&[slow, small]), Some(1));
        assert_eq!(best(&[jpeg, fast, nv12]), Some(2));
        assert_eq!(best(&[large, fast]), Some(1));
        // Without a rate it still films.
        assert_eq!(
            best(&[offer(0, 0, 30, Nv12), offer(640, 480, 0, Jpeg)]),
            Some(1)
        );
        assert_eq!(best(&[]), None);
    }

    #[test]
    fn rows_may_be_longer_than_the_picture() {
        // Four by two in rows of six. 9 is what nobody may see.
        let bytes = [
            1, 2, 3, 4, 9, 9, //
            5, 6, 7, 8, 9, 9, //
            10, 20, 11, 21, 9, 9,
        ];
        let picture = from_nv12(&bytes, 6, (4, 2)).expect("a picture");
        let ((y, u, v), strides) = (picture.data(), picture.strides());
        assert_eq!(y[..4], [1, 2, 3, 4]);
        assert_eq!(y[strides.0 as usize..][..4], [5, 6, 7, 8]);
        assert_eq!((&u[..2], &v[..2]), (&[10, 11][..], &[20, 21][..]));
    }

    #[test]
    fn a_picture_that_cannot_be_is_left_out() {
        assert!(from_nv12(&[0; 17], 4, (4, 3)).is_some());
        assert!(from_nv12(&[0; 15], 4, (4, 3)).is_none());
        assert!(from_nv12(&[0; 11], 4, (4, 2)).is_none());
        assert!(from_nv12(&[0; 64], 2, (4, 2)).is_none());
        assert!(from_nv12(&[], 0, (0, 0)).is_none());
        assert!(from_nv12(&[0; 64], u32::MAX, (4, u32::MAX)).is_none());
    }
}
