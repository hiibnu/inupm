//! What a picture is and how large it is, from the start of its file. Decoding
//! a huge one takes seconds and much memory, so this comes first.

use gpui_kit::ImageFormat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub format: ImageFormat,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoShape {
    /// It is something else than a still PNG, JPEG, or WebP.
    Other,
    /// It ends too early or makes no sense.
    Broken,
}

pub fn shape_of(bytes: &[u8]) -> Result<Shape, NoShape> {
    let (format, sides) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        (ImageFormat::Png, png(bytes))
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        (ImageFormat::Jpeg, jpeg(bytes))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        if is_moving_webp(bytes) {
            return Err(NoShape::Other);
        }
        (ImageFormat::Webp, webp(bytes))
    } else {
        return Err(NoShape::Other);
    };
    match sides {
        Some((width, height)) if width > 0 && height > 0 => Ok(Shape {
            format,
            width,
            height,
        }),
        _ => Err(NoShape::Broken),
    }
}

fn at<const N: usize>(bytes: &[u8], start: usize) -> Option<[u8; N]> {
    bytes.get(start..)?.first_chunk().copied()
}

fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    let is_header = at(bytes, 12)? == *b"IHDR";
    let sides = (at(bytes, 16)?, at(bytes, 20)?);
    is_header.then(|| (u32::from_be_bytes(sides.0), u32::from_be_bytes(sides.1)))
}

/// Goes from segment to segment until the one that begins a frame.
fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut place = 2;
    loop {
        let [mark, kind] = at(bytes, place)?;
        if mark != 0xFF {
            return None;
        }
        match kind {
            // Filling before the kind.
            0xFF => place += 1,
            // These have no length.
            0x01 | 0xD0..=0xD7 => place += 2,
            // Tables of codes share the range of the frames.
            0xC0..=0xCF if ![0xC4, 0xC8, 0xCC].contains(&kind) => {
                let height = u16::from_be_bytes(at(bytes, place + 5)?);
                let width = u16::from_be_bytes(at(bytes, place + 7)?);
                // Without its end it was cut off, and the decoder would fill the
                // rest with grey. A small picture inside ends before the frame.
                let rest = bytes.get(place..)?;
                let is_whole = rest.windows(2).rev().any(|it| it == [0xFF, 0xD9]);
                return is_whole.then_some((width.into(), height.into()));
            }
            // The picture itself, or its end, came before any frame.
            0xD9 | 0xDA => return None,
            _ => {
                let length = u16::from_be_bytes(at(bytes, place + 2)?);
                place += 2 + usize::from(length.max(2));
            }
        }
    }
}

fn is_moving_webp(bytes: &[u8]) -> bool {
    const MOVES: u8 = 0b10;
    at(bytes, 12) == Some(*b"VP8X") && at(bytes, 20).is_some_and(|[flags]| flags & MOVES != 0)
}

fn webp(bytes: &[u8]) -> Option<(u32, u32)> {
    if at(bytes, 12)? != *b"VP8X" {
        return webp_part(bytes, 12);
    }
    let side = |start| {
        let [low, middle, high] = at(bytes, start)?;
        Some(u32::from_le_bytes([low, middle, high, 0]) + 1)
    };
    let sides = (side(24)?, side(27)?);
    let mut is_there = false;
    let mut place = 12;
    while let Some(kind) = at::<4>(bytes, place) {
        // The decoder makes room for this one before it compares the two.
        if matches!(&kind, b"VP8 " | b"VP8L") {
            if webp_part(bytes, place)? != sides {
                return None;
            }
            is_there = true;
        }
        let length = u32::from_le_bytes(at(bytes, place + 4)?);
        let length = usize::try_from(length).ok()?;
        place = place.checked_add(8)?.checked_add(length)?;
        place = place.checked_add(length % 2)?;
    }
    is_there.then_some(sides)
}

/// The size of the picture in the part that begins at `start`.
fn webp_part(bytes: &[u8], start: usize) -> Option<(u32, u32)> {
    const FOURTEEN_BITS: u32 = 0x3FFF;
    let bytes = bytes.get(start..)?;
    match &at(bytes, 0)? {
        b"VP8L" => {
            let [mark] = at(bytes, 8)?;
            let bits = u32::from_le_bytes(at(bytes, 9)?);
            let sides = (bits & FOURTEEN_BITS, bits >> 14 & FOURTEEN_BITS);
            (mark == 0x2F).then_some((sides.0 + 1, sides.1 + 1))
        }
        b"VP8 " => {
            let is_frame = at(bytes, 11)? == [0x9D, 0x01, 0x2A];
            let side = |start| {
                let side = u16::from_le_bytes(at(bytes, start)?);
                Some(u32::from(side) & FOURTEEN_BITS)
            };
            let sides = (side(14)?, side(16)?);
            is_frame.then_some(sides)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sides(bytes: &[u8]) -> Result<(u32, u32), NoShape> {
        shape_of(bytes).map(|it| (it.width, it.height))
    }

    fn webp_of(kind: [u8; 4], rest: &[u8]) -> Vec<u8> {
        [b"RIFF\0\0\0\0WEBP", &kind[..], b"\0\0\0\0", rest].concat()
    }

    #[test]
    fn the_size_stands_at_the_start_of_every_format() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR\0\0\x20\0\0\0\x10\0";
        assert_eq!(sides(png), Ok((8192, 4096)));

        let jpeg = [
            &b"\xff\xd8\xff\xe1\0\x06Exif\xff\xff\xc4\0\x03\0"[..],
            b"\xff\xc2\0\x11\x08\x17\xa0\x1f\x80\x03\xff\xd9",
        ];
        assert_eq!(sides(&jpeg.concat()), Ok((8064, 6048)));

        let whole = webp_of(*b"VP8L", &[0x2F, 0x09, 0xC0, 0x04, 0]);
        assert_eq!(sides(&whole), Ok((10, 20)));
        let lossy = webp_of(*b"VP8 ", &[0, 0, 0, 0x9D, 1, 0x2A, 44, 1, 200, 0]);
        assert_eq!(sides(&lossy), Ok((300, 200)));
    }

    #[test]
    fn a_picture_larger_than_it_says_is_broken() {
        // The decoder reads all of the inner picture before it compares them.
        let canvas = b"\0\0\0\0\x09\0\0\x0f\0\0";
        let with = |inner: Vec<u8>| {
            let mut file = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0".to_vec();
            file.extend(canvas);
            // A part of an odd length is filled up.
            file.extend(b"ICCP\x03\0\0\0abc\0");
            file.extend(&inner[12..]);
            file
        };
        let lossy = |high| {
            let inner = [0, 0, 0, 0x9D, 1, 0x2A, 10, high, 16, 0];
            with(webp_of(*b"VP8 ", &inner))
        };
        assert_eq!(sides(&lossy(0)), Ok((10, 16)));
        assert_eq!(sides(&lossy(0x3F)), Err(NoShape::Broken));
        let whole = with(webp_of(*b"VP8L", &[0x2F, 0xFF, 0xFF, 0xFF, 0x0F]));
        assert_eq!(sides(&whole), Err(NoShape::Broken));
        // Without a picture in it there is nothing to show.
        assert_eq!(sides(&lossy(0)[..38]), Err(NoShape::Broken));
    }

    #[test]
    fn what_moves_or_is_no_picture_is_something_else() {
        let moving = webp_of(*b"VP8X", b"\x02\0\0\0\xff\x0f\0\xff\x07\0");
        for other in [&moving[..], b"GIF89a", b"<svg/>", b"%PDF", b""] {
            assert_eq!(sides(other), Err(NoShape::Other));
        }
    }

    #[test]
    fn a_file_that_ends_early_is_broken() {
        let whole = [
            &b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR\0\0\0\x20\0\0\0\x10"[..],
            b"\xff\xd8\xff\xe1\0\x06Exif\xff\xc0\0\x11\x08\0\x20\0\x20\x03\xff\xd9",
            &webp_of(*b"VP8L", &[0x2F, 0x09, 0xC0, 0x04, 0]),
        ];
        for file in whole {
            assert!(sides(file).is_ok());
            for end in 12..file.len() - 1 {
                assert!(sides(&file[..end]).is_err(), "{end} of {file:?}");
            }
        }
        let nothing = b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR\0\0\0\0\0\0\0\x10";
        assert_eq!(sides(nothing), Err(NoShape::Broken));
        assert_eq!(sides(b"\xff\xd8\xff\xda\0\x02"), Err(NoShape::Broken));
    }
}
