//! Photos of people: reading a picture from a file, cutting a square out of it,
//! and showing that square.

mod encode;
mod kept;
mod shape;

use std::{fs, path::Path, sync::Arc};

use gpui_kit::{
    Bounds, Image, ImageFormat, Pixels, Point, RenderImage, SvgRenderer, point, px, size,
};
use inupm_domain::Picture;

use crate::files::{picture_size, reduced};
pub(crate) use kept::{Face, face, forget};
use shape::{NoShape, Shape, shape_of};

/// Pixels along a photo that is kept.
const SIDE: u16 = 256;
const MOST_BYTES: u64 = 25 * 1024 * 1024;
/// For a photo that is shown. All of ours are smaller, but an import can hold
/// anything.
const MOST_PIXELS_KEPT: u64 = 1024 * 1024;
/// Enough for the cameras of phones. Decoded, one pixel takes four bytes.
const MOST_PIXELS: u64 = 50_000_000;
/// The longer side of a picture while someone cuts a photo out of it.
const LONGEST: usize = 1600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotoProblem {
    /// It is something else than a still PNG, JPEG, or WebP.
    Other,
    /// It cannot be read.
    Broken,
    /// The file is too large.
    Heavy,
    /// The picture has too many pixels.
    Wide,
}

fn check(bytes: &[u8], most_pixels: u64) -> Result<Shape, PhotoProblem> {
    let shape = shape_of(bytes).map_err(|why| match why {
        NoShape::Other => PhotoProblem::Other,
        NoShape::Broken => PhotoProblem::Broken,
    })?;
    if u64::from(shape.width) * u64::from(shape.height) > most_pixels {
        return Err(PhotoProblem::Wide);
    }
    Ok(shape)
}

fn decode(
    bytes: Vec<u8>,
    format: ImageFormat,
    longest: usize,
    renderer: &SvgRenderer,
) -> Option<Arc<RenderImage>> {
    // The decoder also turns it the way the camera was held.
    let image = Image::from_bytes(format, bytes)
        .to_image_data(renderer.clone())
        .ok()?;
    let small = reduced(&image, longest);
    let small = small.and_then(|small| small.to_image_data(renderer.clone()).ok());
    Some(small.unwrap_or(image))
}

/// Decodes a photo that is kept.
fn decode_kept(photo: &Picture, side: u16, renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
    let format = check(&photo.bytes, MOST_PIXELS_KEPT).ok()?.format;
    decode(photo.bytes.to_vec(), format, side.into(), renderer)
}

/// Reads a picture to cut a photo out of. It takes long, so it belongs in the
/// background.
pub fn read_photo(path: &Path, renderer: &SvgRenderer) -> Result<Arc<RenderImage>, PhotoProblem> {
    let facts = fs::metadata(path).map_err(|_| PhotoProblem::Broken)?;
    // Opening anything else, such as a pipe, can wait forever.
    if !facts.is_file() {
        return Err(PhotoProblem::Other);
    }
    if facts.len() > MOST_BYTES {
        return Err(PhotoProblem::Heavy);
    }
    let bytes = fs::read(path).map_err(|_| PhotoProblem::Broken)?;
    let format = check(&bytes, MOST_PIXELS)?.format;
    decode(bytes, format, LONGEST, renderer).ok_or(PhotoProblem::Broken)
}

/// The square of a picture that becomes a photo, in its pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    width: f32,
    height: f32,
    center: Point<f32>,
    zoom: f32,
}

impl Crop {
    pub const MOST_ZOOM: f32 = 4.;

    /// The largest square in the middle.
    pub fn new(image: &RenderImage) -> Self {
        let shape = picture_size(image);
        Self {
            width: shape.width,
            height: shape.height,
            center: point(shape.width / 2., shape.height / 2.),
            zoom: 1.,
        }
    }

    fn side(&self) -> f32 {
        self.width.min(self.height) / self.zoom
    }

    /// Makes the picture larger or smaller around the middle of the square.
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(1., Self::MOST_ZOOM);
        self.stay_inside();
    }

    /// Moves the picture behind the square, by parts of the square.
    pub fn drag(&mut self, right: f32, down: f32) {
        self.center.x -= right * self.side();
        self.center.y -= down * self.side();
        self.stay_inside();
    }

    fn stay_inside(&mut self) {
        let half = self.side() / 2.;
        self.center.x = self.center.x.clamp(half, self.width - half);
        self.center.y = self.center.y.clamp(half, self.height - half);
    }

    /// Where the whole picture is when the square fills a place.
    pub fn picture_bounds(&self, place: Bounds<Pixels>) -> Bounds<Pixels> {
        let scale = place.size.width / px(self.side());
        let (width, height) = (self.width * scale, self.height * scale);
        let start = place.center() - point(px(self.center.x * scale), px(self.center.y * scale));
        Bounds::new(start, size(px(width), px(height)))
    }

    /// Cuts the square out, as a small file without anything else in it. It
    /// belongs in the background.
    pub fn cut(&self, image: &RenderImage) -> Option<Picture> {
        let half = self.side() / 2.;
        let corner = (self.center.x - half, self.center.y - half);
        let pixels = sample(image, corner, self.side())?;
        Picture::read(encode::jpeg(SIDE, &pixels)).ok()
    }
}

/// Parts of a pixel, so that everything below counts in whole numbers.
const PARTS: usize = 256;

/// The pixels of a square, each the mean of what it covers.
fn sample(image: &RenderImage, corner: (f32, f32), side: f32) -> Option<Vec<[u8; 3]>> {
    let shape = image.size(0);
    let (width, height) = (
        usize::try_from(shape.width.0).ok()?,
        usize::try_from(shape.height.0).ok()?,
    );
    let source = image.as_bytes(0)?.as_chunks::<4>().0;
    if width == 0 || source.len() != width * height {
        return None;
    }
    // GPUI rounds these down, and nothing here is below zero.
    let whole = |length: f32| usize::from(px(length * 256.));
    let (left, top, side) = (whole(corner.0), whole(corner.1), whole(side));
    let count = usize::from(SIDE);
    let looks = side.div_ceil(count * PARTS).clamp(1, 8);
    // The pixels on both sides of a place, and how much the second one counts.
    let between = |start: usize, at: usize, end: usize| {
        let place = start + side * (2 * at + 1) / (2 * count * looks);
        let place = place.saturating_sub(PARTS / 2);
        let first = (place / PARTS).min(end - 1);
        (first, (first + 1).min(end - 1), place % PARTS)
    };
    let columns: Vec<_> = (0..count * looks)
        .map(|at| between(left, at, width))
        .collect();
    let rows: Vec<_> = (0..count * looks)
        .map(|at| between(top, at, height))
        .collect();

    let mut pixels = Vec::with_capacity(count * count);
    for rows in rows.chunks_exact(looks) {
        for columns in columns.chunks_exact(looks) {
            let mut sum = [0; 3];
            for (above, below, down) in rows {
                for (before, after, right) in columns {
                    let near = [
                        (above * width + before, (PARTS - down) * (PARTS - right)),
                        (above * width + after, (PARTS - down) * right),
                        (below * width + before, down * (PARTS - right)),
                        (below * width + after, down * right),
                    ];
                    for (at, share) in near {
                        let [blue, green, red, alpha] = source[at].map(usize::from);
                        // What can be seen through becomes white.
                        for (sum, value) in sum.iter_mut().zip([red, green, blue]) {
                            *sum += (value * alpha + 255 * (255 - alpha)) * share;
                        }
                    }
                }
            }
            let all = looks * looks * PARTS * PARTS * 255;
            pixels.push(sum.map(|sum| u8::try_from((sum + all / 2) / all).unwrap_or(u8::MAX)));
        }
    }
    Some(pixels)
}

#[cfg(test)]
mod tests;
