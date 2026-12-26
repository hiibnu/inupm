//! Writes a small picture as a PNG. GPUI reads pictures but writes none. The
//! file holds only what a decoder needs: no name, no time, no place.

/// The largest block without compression. An emoji is so small that nothing is
/// gained by more.
const BLOCK: usize = 0xFFFF;

/// The sum that ends every part of the file.
fn crc(parts: [&[u8]; 2]) -> u32 {
    let bytes = parts.into_iter().flatten();
    !bytes.fold(u32::MAX, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            (sum >> 1) ^ (0xEDB8_8320 & (sum & 1).wrapping_neg())
        })
    })
}

fn adler(bytes: &[u8]) -> u32 {
    let (one, two) = bytes.iter().fold((1_u32, 0_u32), |(one, two), byte| {
        let one = (one + u32::from(*byte)) % 65_521;
        (one, (two + one) % 65_521)
    });
    two << 16 | one
}

fn chunk(file: &mut Vec<u8>, kind: [u8; 4], content: &[u8]) {
    let length = u32::try_from(content.len()).unwrap_or(u32::MAX);
    file.extend(length.to_be_bytes());
    file.extend(kind);
    file.extend(content);
    file.extend(crc([&kind, content]).to_be_bytes());
}

/// `pixels` are red, green, blue, and how solid each one is, row by row.
pub fn png(width: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    let row = usize::try_from(width).unwrap_or(1).max(1);
    let height = u32::try_from(pixels.len() / row).unwrap_or(0);
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    // Eight bits for each of four values, and nothing special.
    header.extend([8, 6, 0, 0, 0]);
    chunk(&mut file, *b"IHDR", &header);
    let mut rows = Vec::with_capacity(pixels.len() * 4 + pixels.len() / row);
    for line in pixels.chunks_exact(row) {
        // Every row says that it is as it stands.
        rows.push(0);
        rows.extend(line.as_flattened());
    }
    let mut data = vec![0x78, 0x01];
    let last = rows.len().div_ceil(BLOCK).saturating_sub(1);
    for (ix, block) in rows.chunks(BLOCK).enumerate() {
        let length = u16::try_from(block.len()).unwrap_or(u16::MAX);
        data.push(u8::from(ix == last));
        data.extend(length.to_le_bytes());
        data.extend((!length).to_le_bytes());
        data.extend(block);
    }
    data.extend(adler(&rows).to_be_bytes());
    chunk(&mut file, *b"IDAT", &data);
    chunk(&mut file, *b"IEND", &[]);
    file
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::{Image, ImageFormat, SvgRenderer};

    use super::*;

    #[test]
    fn others_read_the_same_picture() {
        let pixels: Vec<_> = (0..128_u8)
            .flat_map(|y| (0..100_u8).map(move |x| [x * 2, y * 2, x ^ y, 255]))
            .collect();
        let file = png(100, &pixels);
        let image = Image::from_bytes(ImageFormat::Png, file);
        let image = image.to_image_data(SvgRenderer::new(Arc::new(())));
        let image = image.expect("a picture that others can read");
        assert_eq!((image.size(0).width.0, image.size(0).height.0), (100, 128));
        let shown = image.as_bytes(0).expect("a frame").as_chunks::<4>().0;
        for (wanted, [blue, green, red, alpha]) in pixels.iter().zip(shown) {
            assert_eq!(*wanted, [*red, *green, *blue, *alpha]);
        }
    }
}
