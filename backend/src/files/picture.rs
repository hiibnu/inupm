//! What kind of picture some bytes begin with, and how large it is. Nothing is
//! ever decoded here.

/// Further in, no picture says how large it is, not even a photo with a
/// preview and a colour profile before that.
pub const ENOUGH: u64 = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The word of the database.
    pub format: &'static str,
    pub width: u32,
    pub height: u32,
}

/// `None` for anything but a PNG, JPEG, GIF, or WebP with a size.
pub fn look(bytes: &[u8]) -> Option<Picture> {
    let (format, (width, height)) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("png", png(bytes)?)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        ("gif", (little(bytes, 6, 2)?, little(bytes, 8, 2)?))
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        ("jpeg", jpeg(bytes)?)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12)? == b"WEBP" {
        ("webp", webp(bytes)?)
    } else {
        return None;
    };
    let is_size = |it: u32| it > 0 && i32::try_from(it).is_ok();
    (is_size(width) && is_size(height)).then_some(Picture {
        format,
        width,
        height,
    })
}

fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    (bytes.get(12..16)? == b"IHDR").then_some(())?;
    Some((big(bytes, 16, 4)?, big(bytes, 20, 4)?))
}

/// Goes from segment to segment until the one that begins a frame.
fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        (*bytes.get(at)? == 0xff).then_some(())?;
        let marker = *bytes.get(at + 1)?;
        match marker {
            // Any number of them may stand before a marker.
            0xff => at += 1,
            0x01 | 0xd0..=0xd7 => at += 2,
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                return Some((big(bytes, at + 7, 2)?, big(bytes, at + 5, 2)?));
            }
            // The picture itself or its end came first.
            0xd8..=0xda => return None,
            _ => {
                let length = usize::try_from(big(bytes, at + 2, 2)?).ok()?;
                (length >= 2).then_some(())?;
                at += 2 + length;
            }
        }
    }
}

fn webp(bytes: &[u8]) -> Option<(u32, u32)> {
    match bytes.get(12..16)? {
        b"VP8 " => {
            (bytes.get(23..26)? == b"\x9d\x01\x2a").then_some(())?;
            let side = |at| little(bytes, at, 2).map(|it| it & 0x3fff);
            Some((side(26)?, side(28)?))
        }
        b"VP8L" => {
            (*bytes.get(20)? == 0x2f).then_some(())?;
            let sides = little(bytes, 21, 4)?;
            Some(((sides & 0x3fff) + 1, (sides >> 14 & 0x3fff) + 1))
        }
        b"VP8X" => Some((little(bytes, 24, 3)? + 1, little(bytes, 27, 3)? + 1)),
        _ => None,
    }
}

fn big(bytes: &[u8], at: usize, length: usize) -> Option<u32> {
    let bytes = bytes.get(at..at + length)?;
    Some(bytes.iter().fold(0, |all, it| all << 8 | u32::from(*it)))
}

fn little(bytes: &[u8], at: usize, length: usize) -> Option<u32> {
    let bytes = bytes.get(at..at + length)?;
    let all = bytes.iter().rev();
    Some(all.fold(0, |all, it| all << 8 | u32::from(*it)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(bytes: &[u8]) -> Option<(&'static str, u32, u32)> {
        look(bytes).map(|it| (it.format, it.width, it.height))
    }

    fn webp_with(chunk: &[u8]) -> Vec<u8> {
        [b"RIFF\0\0\0\0WEBP".as_slice(), chunk].concat()
    }

    #[test]
    fn every_kind_says_how_large_it_is() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x02\0\0\0\x01\x2c";
        assert_eq!(found(png), Some(("png", 512, 300)));
        assert_eq!(found(b"GIF89a\x0a\0\x14\0"), Some(("gif", 10, 20)));
        // A preview with a frame of its own, padding, then a progressive one.
        let jpeg = b"\xff\xd8\xff\xe1\0\x08\xff\xc0\0\x01\0\x01\xff\xff\xc2\0\x11\x08\x01\0\x02\0";
        assert_eq!(found(jpeg), Some(("jpeg", 512, 256)));
        let lossy = webp_with(b"VP8 \0\0\0\0\0\0\0\x9d\x01\x2a\x40\0\x20\0");
        assert_eq!(found(&lossy), Some(("webp", 64, 32)));
        let sides: u32 = 63 | 31 << 14;
        let lossless = [b"VP8L\0\0\0\0\x2f".as_slice(), &sides.to_le_bytes()].concat();
        assert_eq!(found(&webp_with(&lossless)), Some(("webp", 64, 32)));
        let large = webp_with(b"VP8X\0\0\0\0\0\0\0\0\x3f\0\0\x1f\0\0");
        assert_eq!(found(&large), Some(("webp", 64, 32)));
    }

    #[test]
    fn nothing_else_is_a_picture() {
        for other in [
            b"".as_slice(),
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
            b"<html>",
            b"\x89PNG\r\n\x1a\n",
            b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\0\0\0\0\x01",
            b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\xff\xff\xff\xff\0\0\0\x01",
            b"\xff\xd8\xff",
            b"\xff\xd8\xff\xe0\0\0\0\0\0\0\0\0",
            b"\xff\xd8\xff\xda\0\x02",
            b"\xff\xd8\xff\xe0\xff\xff",
            b"RIFF",
            b"RIFF\0\0\0\0WAVEfmt ",
            b"RIFF\0\0\0\0WEBPVP8X",
        ] {
            assert_eq!(found(other), None, "{other:?}");
        }
    }
}
