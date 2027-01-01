//! What the cameras of Linux send, as pictures for the encoder: half of the colours
//! in both directions, and from 16 to 235. Needs no camera, so macOS tests it too.

use livekit::webrtc::prelude::I420Buffer;
use zune_jpeg::{
    JpegDecoder,
    zune_core::{bytestream::ZCursor, options::DecoderOptions},
};

use super::offers::{Kind, from_nv12};
use crate::pixels::{COLOURS, LIGHT};

/// What is known here, by the four letters that V4L2 has for a format.
pub(super) fn kind_of(code: [u8; 4]) -> Option<Kind> {
    match &code {
        b"NV12" => Some(Kind::Nv12),
        b"YUYV" => Some(Kind::Other),
        b"MJPG" => Some(Kind::Jpeg),
        _ => None,
    }
}

/// How a picture lies in its bytes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shape {
    pub kind: Kind,
    /// Both are even and not 0.
    pub size: (u32, u32),
    /// How many bytes one row has. Some drivers say 0, and a JPEG has no rows.
    pub stride: u32,
}

/// `None` if the bytes are not a whole picture, as the first ones of a camera often
/// are not.
pub(super) fn read(bytes: &[u8], shape: Shape) -> Option<I420Buffer> {
    match shape.kind {
        Kind::Nv12 => from_nv12(bytes, shape.stride.max(shape.size.0), shape.size),
        Kind::Other => from_yuyv(bytes, shape.stride, shape.size),
        Kind::Jpeg => from_jpeg(bytes, shape.size),
    }
}

fn from_yuyv(bytes: &[u8], stride: u32, size: (u32, u32)) -> Option<I420Buffer> {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let stride = (stride as usize).max(width * 2);
    // The last row may come without what fills up the others.
    if bytes.len() < stride * (height - 1) + width * 2 {
        return None;
    }
    let mut picture = I420Buffer::new(size.0, size.1);
    let strides = picture.strides();
    let (y, u, v) = picture.data_mut();
    let y = y.chunks_mut(strides.0 as usize);
    for (from, to) in bytes.chunks(stride).zip(y).take(height) {
        for (to, from) in to[..width].iter_mut().zip(from.iter().step_by(2)) {
            *to = *from;
        }
    }
    // Every second row of colours is left out.
    let rows = bytes.chunks(stride).step_by(2).take(height / 2);
    let u = u.chunks_mut(strides.1 as usize);
    let v = v.chunks_mut(strides.2 as usize);
    for (from, (u, v)) in rows.zip(u.zip(v)) {
        let colours = u[..width / 2].iter_mut().zip(&mut v[..width / 2]);
        for (from, (u, v)) in from.as_chunks::<4>().0.iter().zip(colours) {
            (*u, *v) = (from[1], from[3]);
        }
    }
    Some(picture)
}

/// The last two bytes of every JPEG, which some cameras never send.
const END: &[u8] = &[0xff, 0xd9];

fn from_jpeg(bytes: &[u8], size: (u32, u32)) -> Option<I420Buffer> {
    let whole = DecoderOptions::default();
    let used = bytes.iter().rposition(|it| *it != 0).map_or(0, |at| at + 1);
    if bytes[..used].ends_with(END) {
        return decode(bytes, whole, size);
    }
    // With an end, one that was cut in the middle would pass too, if not for `strict`.
    let ended = [bytes, END].concat();
    decode(&ended, whole.set_strict_mode(true), size).or_else(|| decode(bytes, whole, size))
}

/// JPEG uses all 256 steps. Most cameras have more colours in it than wanted, and
/// then every second row or column of them is left out.
fn decode(bytes: &[u8], options: DecoderOptions, size: (u32, u32)) -> Option<I420Buffer> {
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().ok()?;
    let mut raw = decoder.raw_output();
    if raw.num_components() != Some(3) {
        return None;
    }
    let [light, first, second, _] = raw.layout()?;
    let strides = [light, first, second].map(|it| it.stride);
    let mut planes = [light, first, second].map(|it| vec![0; it.byte_size]);
    let mut views = planes.each_mut().map(Vec::as_mut_slice);
    raw.decode_into_planes_strided(&mut views, &strides).ok()?;

    let mut picture = I420Buffer::new(size.0, size.1);
    let to_strides = picture.strides();
    let to = picture.data_mut();
    let size = (size.0 as usize, size.1 as usize);
    let across = step(
        light.horizontal_sampling_factor,
        first.horizontal_sampling_factor,
    )?;
    let down = step(
        light.vertical_sampling_factor,
        first.vertical_sampling_factor,
    )?;
    let whole = ((1, 1), &LIGHT, size);
    let half = ((across, down), &COLOURS, (size.0 / 2, size.1 / 2));
    for (from, plane, to, to_stride, (steps, table, size)) in [
        (&planes[0], light, to.0, to_strides.0, whole),
        (&planes[1], first, to.1, to_strides.1, half),
        (&planes[2], second, to.2, to_strides.2, half),
    ] {
        // Some are a little larger than the camera says, and then the rest goes.
        if plane.width.div_ceil(steps.0) < size.0 || plane.height.div_ceil(steps.1) < size.1 {
            return None;
        }
        let rows = from.chunks(plane.stride).step_by(steps.1);
        for (from, to) in rows.zip(to.chunks_mut(to_stride as usize)).take(size.1) {
            for (to, from) in to[..size.0].iter_mut().zip(from.iter().step_by(steps.0)) {
                *to = table[usize::from(*from)];
            }
        }
    }
    Some(picture)
}

/// How far the next colour is that is taken: there should be one for two pixels.
fn step(light: usize, colours: usize) -> Option<usize> {
    if light == colours {
        Some(2)
    } else {
        (light == colours * 2).then_some(1)
    }
}

#[cfg(test)]
mod tests {
    use livekit::webrtc::prelude::VideoBuffer;

    use super::*;

    /// 32 by 32 pixels in four equal squares: red and blue, then white and black.
    const JPEG_420: &[u8] = include_bytes!("../../fixtures/420.jpg");
    const JPEG_422: &[u8] = include_bytes!("../../fixtures/422.jpg");
    const RED: [u8; 3] = [81, 90, 240];
    const BLUE: [u8; 3] = [41, 240, 110];
    const WHITE: [u8; 3] = [235, 128, 128];
    const BLACK: [u8; 3] = [16, 128, 128];

    fn seen(kind: Kind, bytes: &[u8], size: (u32, u32), stride: u32) -> Option<I420Buffer> {
        read(bytes, Shape { kind, size, stride })
    }

    /// Brightness and both colours of one pixel.
    fn pixel(picture: &I420Buffer, x: usize, y: usize) -> [u8; 3] {
        let (planes, strides) = (picture.data(), picture.strides());
        let colour = |plane: &[u8], stride: u32| plane[y / 2 * stride as usize + x / 2];
        [
            planes.0[y * strides.0 as usize + x],
            colour(planes.1, strides.1),
            colour(planes.2, strides.2),
        ]
    }

    fn has_four_squares(bytes: &[u8]) {
        let picture = seen(Kind::Jpeg, bytes, (32, 32), 0).expect("a picture");
        for (x, y, wanted) in [
            (0, 0, RED),
            (15, 15, RED),
            (16, 0, BLUE),
            (31, 15, BLUE),
            (0, 16, WHITE),
            (15, 31, WHITE),
            (16, 16, BLACK),
            (31, 31, BLACK),
        ] {
            let seen = pixel(&picture, x, y);
            let mut pairs = seen.iter().zip(wanted);
            let is_near = pairs.all(|(seen, wanted)| seen.abs_diff(wanted) <= 3);
            assert!(is_near, "{seen:?} for {wanted:?} at {x}, {y}");
        }
    }

    /// As most cameras send it: without the tables that everyone knows.
    fn without_tables(jpeg: &[u8]) -> Vec<u8> {
        let mut bytes = jpeg[..2].to_vec();
        let mut rest = &jpeg[2..];
        while let [0xff, kind, high, low, ..] = *rest {
            let length = 2 + usize::from(u16::from_be_bytes([high, low]));
            if kind != 0xc4 {
                bytes.extend(&rest[..length]);
            }
            rest = &rest[length..];
            if kind == 0xda {
                break;
            }
        }
        bytes.extend(rest);
        bytes
    }

    #[test]
    fn a_jpeg_of_either_kind_becomes_a_narrow_picture() {
        for jpeg in [JPEG_420, JPEG_422] {
            has_four_squares(jpeg);
            let bare = without_tables(jpeg);
            assert!(bare.len() + 400 < jpeg.len());
            has_four_squares(&bare);
            // With what a driver fills up with.
            has_four_squares(&[&bare, &[0; 100][..]].concat());
            has_four_squares(&[&bare, &[7; 100][..]].concat());
            // Without its end.
            let endless = &bare[..bare.len() - 2];
            has_four_squares(endless);
            has_four_squares(&[endless, &[0; 100][..]].concat());
        }
    }

    #[test]
    fn a_jpeg_that_is_cut_or_too_small_is_left_out() {
        for jpeg in [JPEG_420, JPEG_422] {
            for length in [0, 2, 100, jpeg.len() - 20, jpeg.len() - 4] {
                assert!(seen(Kind::Jpeg, &jpeg[..length], (32, 32), 0).is_none());
            }
            assert!(seen(Kind::Jpeg, &[0; 500], (32, 32), 0).is_none());
            assert!(seen(Kind::Jpeg, jpeg, (34, 32), 0).is_none());
            assert!(seen(Kind::Jpeg, jpeg, (32, 34), 0).is_none());
            // A little more than was asked for is cut off.
            let picture = seen(Kind::Jpeg, jpeg, (30, 18), 0).expect("a picture");
            assert_eq!((picture.width(), picture.height()), (30, 18));
            assert!(pixel(&picture, 29, 17)[0] <= 19);
        }
    }

    #[test]
    fn yuyv_keeps_brightness_and_every_second_row_of_colours() {
        let rows = [
            [10, 1, 20, 2, 30, 3, 40, 4, 99, 99],
            [50, 5, 60, 6, 70, 7, 80, 8, 99, 99],
        ];
        let bytes = rows.concat();
        let check = |bytes: &[u8], stride| {
            let picture = seen(Kind::Other, bytes, (4, 2), stride).expect("a picture");
            assert_eq!(pixel(&picture, 0, 0), [10, 1, 2]);
            assert_eq!(pixel(&picture, 3, 0), [40, 3, 4]);
            assert_eq!(pixel(&picture, 1, 1), [60, 1, 2]);
            assert_eq!(pixel(&picture, 2, 1), [70, 3, 4]);
        };
        check(&bytes, 10);
        check(&bytes[..18], 10);
        check(&[&rows[0][..8], &rows[1][..8]].concat(), 0);
        assert!(seen(Kind::Other, &bytes[..17], (4, 2), 10).is_none());
        assert!(seen(Kind::Other, &[], (4, 2), 10).is_none());
    }

    #[test]
    fn nv12_comes_also_from_a_driver_that_names_no_stride() {
        let bytes = [10, 20, 30, 40, 50, 60, 70, 80, 1, 2, 3, 4];
        for stride in [0, 4] {
            let picture = seen(Kind::Nv12, &bytes, (4, 2), stride).expect("a picture");
            assert_eq!(pixel(&picture, 0, 0), [10, 1, 2]);
            assert_eq!(pixel(&picture, 3, 1), [80, 3, 4]);
        }
        assert!(seen(Kind::Nv12, &bytes[..11], (4, 2), 4).is_none());
        assert_eq!(kind_of(*b"GREY"), None);
    }
}
