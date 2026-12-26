//! Pictures that move. A few bytes are enough for one more frame, but decoded
//! every frame is as large as the whole picture, so a small file from someone
//! else could fill the memory.

use gpui_kit::ImageFormat;

const EXTENSION: u8 = 0x21;
const FRAME: u8 = 0x2C;
const END: u8 = 0x3B;

/// The same file if all of its frames fit into `most` bytes. Otherwise a GIF
/// keeps only its first frame, and nothing is left of a WebP.
pub(crate) fn that_fits(format: ImageFormat, mut bytes: Vec<u8>, most: u64) -> Option<Vec<u8>> {
    match format {
        ImageFormat::Gif => {
            if let Some(end) = end_of_first(&bytes, most) {
                bytes.truncate(end);
                bytes.push(END);
            }
            Some(bytes)
        }
        ImageFormat::Webp => (moving_webp(&bytes) <= most).then_some(bytes),
        _ => Some(bytes),
    }
}

fn number<const N: usize>(bytes: &[u8], at: usize) -> Option<u64> {
    let part = bytes.get(at..)?.first_chunk::<N>()?;
    let digits = part.iter().rev();
    Some(digits.fold(0, |sum, digit| sum << 8 | u64::from(*digit)))
}

/// How many bytes the colours take that `flags` tells of.
fn colours(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        6 << (flags & 7)
    }
}

/// Where the first frame of a GIF ends, if there are too many. `None` also if
/// it is broken, because then nobody decodes more than what was counted here.
fn end_of_first(bytes: &[u8], most: u64) -> Option<usize> {
    let frame = number::<2>(bytes, 6)? * number::<2>(bytes, 8)? * 4;
    let mut place = 13 + colours(*bytes.get(10)?);
    let (mut first, mut memory) = (None, 0);
    loop {
        let is_frame = match *bytes.get(place)? {
            EXTENSION => {
                place += 2;
                false
            }
            FRAME => {
                // Behind its place and size: its colours, and how it is packed.
                place += 11 + colours(*bytes.get(place + 9)?);
                true
            }
            END => return None,
            // A decoder may know what to do with it, and find more behind it.
            _ => return first,
        };
        loop {
            let length = usize::from(*bytes.get(place)?);
            place += 1 + length;
            if length == 0 {
                break;
            }
        }
        if is_frame {
            memory += frame;
            if first.is_some() && memory > most {
                return first;
            }
            first = first.or(Some(place));
        }
    }
}

/// How many bytes the frames of a WebP take. One that does not move has none.
fn moving_webp(bytes: &[u8]) -> u64 {
    let side = |place| number::<3>(bytes, place).map(|it| it + 1);
    let is_large = bytes.get(12..16) == Some(b"VP8X");
    let Some((width, height)) = side(24).zip(side(27)).filter(|_| is_large) else {
        return 0;
    };
    let (mut place, mut frames) = (12, 0);
    while let Some(size) = number::<4>(bytes, place + 4) {
        frames += u64::from(bytes[place..].starts_with(b"ANMF"));
        let padded = usize::try_from(size + size % 2).unwrap_or(usize::MAX);
        place = place.saturating_add(8).saturating_add(padded);
        if place >= bytes.len() {
            break;
        }
    }
    (width * height * 4).saturating_mul(frames)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::{Image, SvgRenderer};

    use super::*;

    /// A square of one colour with `frames`, each of them one point.
    fn gif_of(side: u16, frames: usize) -> Vec<u8> {
        let mut file = b"GIF89a".to_vec();
        file.extend(side.to_le_bytes());
        file.extend(side.to_le_bytes());
        // Two colours for all frames.
        file.extend([0x80, 0, 0, 200, 20, 10, 0, 0, 0]);
        for _ in 0..frames {
            file.extend([0x21, 0xF9, 4, 0, 5, 0, 0, 0]);
            file.extend([0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0]);
        }
        file.push(END);
        file
    }

    fn frames(file: Vec<u8>) -> usize {
        let image = Image::from_bytes(ImageFormat::Gif, file);
        let image = image.to_image_data(SvgRenderer::new(Arc::new(())));
        image.expect("a picture").frame_count()
    }

    #[test]
    fn a_small_file_with_many_frames_stands_still() {
        let few = gif_of(10, 5);
        assert_eq!(that_fits(ImageFormat::Gif, few.clone(), 2_000), Some(few));
        let many = that_fits(ImageFormat::Gif, gif_of(10, 6), 2_000).expect("one frame");
        assert_eq!(frames(many), 1);
        assert_eq!(frames(gif_of(10, 6)), 6);
        // One frame is a picture like any other.
        let one = gif_of(100, 1);
        assert_eq!(that_fits(ImageFormat::Gif, one.clone(), 2_000), Some(one));
        for end in 0..gif_of(10, 6).len() {
            _ = that_fits(ImageFormat::Gif, gif_of(10, 6)[..end].to_vec(), 2_000);
        }
    }

    #[test]
    fn a_webp_with_too_many_frames_is_not_decoded() {
        let webp = |frames: usize| {
            let mut file = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0\x09\0\0\x09\0\0".to_vec();
            file.extend(b"ANMF\x03\0\0\0abc\0".repeat(frames));
            file
        };
        assert!(that_fits(ImageFormat::Webp, webp(5), 2_000).is_some());
        assert!(that_fits(ImageFormat::Webp, webp(6), 2_000).is_none());
        for end in 0..webp(6).len() {
            _ = that_fits(ImageFormat::Webp, webp(6)[..end].to_vec(), 2_000);
        }
    }
}
