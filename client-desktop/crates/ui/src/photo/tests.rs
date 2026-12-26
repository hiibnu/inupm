use std::path::PathBuf;

use super::*;

fn renderer() -> SvgRenderer {
    SvgRenderer::new(Arc::new(()))
}

/// A picture whose colour says where each pixel is: red to the right, green
/// downwards.
fn map(width: usize, height: usize) -> Arc<RenderImage> {
    let mut file = format!("P6\n{width} {height}\n255\n").into_bytes();
    let part = |at: usize, of: usize| u8::try_from(at * 255 / (of - 1)).expect("a byte");
    for y in 0..height {
        for x in 0..width {
            file.extend([part(x, width), part(y, height), 0]);
        }
    }
    let image = Image::from_bytes(ImageFormat::Pnm, file);
    image.to_image_data(renderer()).expect("a picture")
}

/// Red and green in the corners of what was cut out: the first and the last.
fn corners(crop: &Crop, image: &RenderImage) -> [(u8, u8); 2] {
    let photo = crop.cut(image).expect("a photo");
    let photo = decode_kept(&photo, SIDE, &renderer()).expect("it can be read");
    assert_eq!(picture_size(&photo), size(256., 256.));
    let pixels = photo.as_bytes(0).expect("a frame").as_chunks::<4>().0;
    [pixels[0], pixels[256 * 256 - 1]].map(|it| (it[2], it[1]))
}

fn near(found: [(u8, u8); 2], wanted: [(u8, u8); 2]) {
    let is_near = found
        .iter()
        .zip(wanted)
        .all(|(a, b)| a.0.abs_diff(b.0) <= 6 && a.1.abs_diff(b.1) <= 6);
    assert!(is_near, "{found:?} instead of {wanted:?}");
}

#[test]
fn a_photo_is_what_stands_in_the_square() {
    let image = map(1200, 600);
    let mut crop = Crop::new(&image);
    // The middle half of the width, and the whole height.
    near(corners(&crop, &image), [(64, 0), (191, 255)]);
    // Pulling the picture to the right shows its left end, and no more.
    crop.drag(5., 0.3);
    near(corners(&crop, &image), [(0, 0), (127, 255)]);
    crop.drag(-0.5, 0.);
    near(corners(&crop, &image), [(64, 0), (191, 255)]);
    crop.set_zoom(2.);
    near(corners(&crop, &image), [(96, 64), (159, 191)]);
    crop.drag(-5., -5.);
    near(corners(&crop, &image), [(191, 128), (255, 255)]);
    // Going back leaves no empty edge.
    crop.set_zoom(0.);
    near(corners(&crop, &image), [(127, 0), (255, 255)]);
}

#[test]
fn a_tiny_picture_and_a_strip_fill_the_square_too() {
    let image = map(3, 2);
    corners(&Crop::new(&image), &image);
    let strip = map(1600, 2);
    let mut crop = Crop::new(&strip);
    crop.set_zoom(4.);
    crop.drag(-9999., 9999.);
    corners(&crop, &strip);
}

#[test]
fn what_can_be_seen_through_becomes_white() {
    let mut file = b"P7\nWIDTH 8\nHEIGHT 8\nDEPTH 4\nMAXVAL 255\n\
        TUPLTYPE RGB_ALPHA\nENDHDR\n"
        .to_vec();
    file.extend([0; 8 * 8 * 4]);
    let image = Image::from_bytes(ImageFormat::Pnm, file);
    let image = image.to_image_data(renderer()).expect("a picture");
    near(corners(&Crop::new(&image), &image), [(255, 255); 2]);
}

#[test]
fn the_picture_stands_where_the_square_was_cut() {
    let mut crop = Crop::new(&map(400, 200));
    crop.set_zoom(2.);
    let place = Bounds::new(point(px(10.), px(20.)), size(px(100.), px(100.)));
    let whole = crop.picture_bounds(place);
    assert_eq!(whole.size, size(px(400.), px(200.)));
    assert_eq!(whole.center(), place.center());
}

struct File(PathBuf);

impl File {
    fn new(name: &str, bytes: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!("inupm-photo-{}-{name}", std::process::id()));
        fs::write(&path, bytes).expect("written");
        Self(path)
    }

    fn problem(&self) -> Option<PhotoProblem> {
        read_photo(&self.0, &renderer()).err()
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // An error means that a test removed it.
        _ = fs::remove_file(&self.0);
    }
}

#[test]
fn a_file_that_makes_no_photo_says_why() {
    let photo = encode::jpeg(8, &[[90, 90, 90]; 64]);
    assert_eq!(File::new("good.jpg", &photo).problem(), None);
    // The name does not count.
    assert_eq!(File::new("good.gif", &photo).problem(), None);

    let gif = File::new("moves.jpg", b"GIF89a....");
    assert_eq!(gif.problem(), Some(PhotoProblem::Other));
    let folder = read_photo(&std::env::temp_dir(), &renderer()).err();
    assert_eq!(folder, Some(PhotoProblem::Other));
    let cut = File::new("cut.jpg", &photo[..40]);
    assert_eq!(cut.problem(), Some(PhotoProblem::Broken));
    // Its size is there, but most of the picture is not. The decoder would
    // fill that with grey.
    let half = File::new("half.jpg", &photo[..photo.len() - 4]);
    assert_eq!(half.problem(), Some(PhotoProblem::Broken));
    let longer = File::new("longer.jpg", &[&photo[..], b"more"].concat());
    assert_eq!(longer.problem(), None);
    let gone = read_photo(Path::new("/nothing/here.png"), &renderer()).err();
    assert_eq!(gone, Some(PhotoProblem::Broken));

    // Only its start says how large it is, so nothing tried to decode it.
    let wide = b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR\0\0\x20\0\0\0\x20\0";
    let wide = File::new("wide.png", wide);
    assert_eq!(wide.problem(), Some(PhotoProblem::Wide));
    let heavy = File::new("heavy.jpg", &photo);
    let file = fs::OpenOptions::new().write(true).open(&heavy.0);
    file.and_then(|file| file.set_len(MOST_BYTES + 1))
        .expect("longer");
    assert_eq!(heavy.problem(), Some(PhotoProblem::Heavy));
}

#[test]
fn a_photo_stands_as_the_camera_was_held() {
    // Red on the left, green on the right, and a note that the camera was
    // turned by a quarter.
    let pixels: Vec<_> = (0..64 * 64)
        .map(|at| {
            if at % 64 < 32 {
                [200, 0, 0]
            } else {
                [0, 200, 0]
            }
        })
        .collect();
    let mut photo = encode::jpeg(64, &pixels);
    let note =
        b"\xff\xe1\0\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    photo.splice(2..2, note.iter().copied());
    let file = File::new("turned.jpg", &photo);
    let image = read_photo(&file.0, &renderer()).expect("a picture");
    // A camera also writes there where and when the photo was taken.
    let cut = Crop::new(&image).cut(&image).expect("a photo");
    assert!(!cut.bytes.windows(4).any(|it| it == b"Exif"));
    let [first, last] = corners(&Crop::new(&image), &image);
    assert!(first.0 > 150 && first.1 < 60, "{first:?}");
    assert!(last.0 < 60 && last.1 > 150, "{last:?}");
    let right = image.as_bytes(0).expect("a frame").as_chunks::<4>().0[63];
    assert!(right[2] > 150, "red is above now, not on the left");
}
