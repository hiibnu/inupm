//! Pictures from files, decoded in the background and kept while they are used.

use std::{
    collections::{HashMap, VecDeque},
    hash::{Hash, Hasher},
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    App, Asset, Bounds, Corners, Global, Image, ImageFormat, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderImage, RenderOnce, SharedString, Size, Styled, Task,
    TestSupportExt, Window, WindowId, canvas,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::FluentBuilder,
    px, rems, size,
};
use inupm_domain::{Attachment, FileId, FileProblem};

use super::{
    access::format_of,
    server::{bytes_of, is_on_server},
};
use crate::{Elevation, moving::that_fits, text};

/// Larger pictures are opened with the system instead of being shown here.
pub(super) const LARGEST: u64 = 25 * 1024 * 1024;
/// Decoded pictures take this much memory at most, except those on screen.
const MOST_MEMORY: u64 = 96 * 1024 * 1024;
/// All frames of one picture that moves. Beyond that it stands still.
const MOST_MOVING: u64 = 128 * 1024 * 1024;
/// The longer side of a picture among other things, in its own pixels. That is
/// enough for the largest frame on a dense screen.
const SMALL: usize = 1024;
/// The same for a picture that has the window to itself.
const LARGE: usize = 2560;

/// A picture on its way to the screen.
#[derive(Clone)]
pub enum Shown {
    Loading,
    Ready(Arc<RenderImage>),
    Failed(FileProblem),
}

#[derive(Clone)]
struct Source {
    file: Attachment,
    /// A larger picture is reduced to this. A photo takes 50 MB otherwise.
    longest: usize,
}

// A file never changes what it holds, only its name.
impl Hash for Source {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.file.id.hash(state);
        self.longest.hash(state);
    }
}

enum Loader {}

impl Asset for Loader {
    type Source = Source;
    type Output = Result<Arc<RenderImage>, FileProblem>;

    fn load(
        Source { file, longest }: Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        let bytes = bytes_of(&file, LARGEST, cx);
        async move {
            let bytes = bytes.await?;
            let format = format_of(&bytes).ok_or(FileProblem::Unreadable)?;
            let bytes = that_fits(format, bytes.to_vec(), MOST_MOVING);
            let bytes = bytes.ok_or(FileProblem::TooLarge)?;
            let image = Image::from_bytes(format, bytes).to_image_data(renderer.clone());
            let image = image.map_err(|_| FileProblem::Unreadable)?;
            let shape = image.size(0);
            if shape.width.0 < 1 || shape.height.0 < 1 {
                return Err(FileProblem::Unreadable);
            }
            let reduced = reduced(&image, longest);
            let reduced = reduced.and_then(|image| image.to_image_data(renderer).ok());
            Ok(reduced.unwrap_or(image))
        }
    }
}

/// The same picture with a longer side of `longest`. `None` if it is small
/// enough or moves.
pub(crate) fn reduced(image: &RenderImage, longest: usize) -> Option<Image> {
    if image.frame_count() != 1 || longest_side(image) <= longest {
        return None;
    }
    let (wide, pixels) = small_pixels(image, longest)?;
    let high = pixels.len() / wide;
    // GPUI makes pictures only from files, and this is the plainest format.
    let header = format!(
        "P7\nWIDTH {wide}\nHEIGHT {high}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n"
    );
    let mut file = header.into_bytes();
    file.extend(pixels.as_flattened());
    Some(Image::from_bytes(ImageFormat::Pnm, file))
}

/// The pixels of the first frame with a longer side of at most `longest`: red,
/// green, blue, and how solid each is. Comes with the length of a row.
pub(crate) fn small_pixels(image: &RenderImage, longest: usize) -> Option<(usize, Vec<[u8; 4]>)> {
    let shape = image.size(0);
    let (width, height) = (
        usize::try_from(shape.width.0).ok()?,
        usize::try_from(shape.height.0).ok()?,
    );
    let side = width.max(height).max(1);
    let longest = longest.min(side);
    let (wide, high) = (
        (width * longest / side).max(1),
        (height * longest / side).max(1),
    );
    let bytes = image.as_bytes(0)?;
    let mut pixels = Vec::with_capacity(wide * high);
    for y in 0..high {
        let rows = y * height / high..(y + 1) * height / high;
        for x in 0..wide {
            let columns = x * width / wide..(x + 1) * width / wide;
            // Every new pixel is the mean of those it stands for. Clear ones
            // have no colour that counts.
            let (mut colour, mut alpha, mut count) = ([0_u64; 3], 0_u64, 0_u64);
            for row in rows.clone() {
                let start = row * width;
                let part = &bytes[(start + columns.start) * 4..(start + columns.end) * 4];
                for pixel in part.as_chunks::<4>().0 {
                    let weight = u64::from(pixel[3]);
                    for (sum, value) in colour.iter_mut().zip(pixel) {
                        *sum += u64::from(*value) * weight;
                    }
                    alpha += weight;
                    count += 1;
                }
            }
            // From blue, green, red to red, green, blue.
            let mean = |sum: u64, of: u64| u8::try_from(sum.checked_div(of).unwrap_or(0));
            let pixel = [
                mean(colour[2], alpha),
                mean(colour[1], alpha),
                mean(colour[0], alpha),
                mean(alpha, count),
            ];
            pixels.push(pixel.map(|value| value.unwrap_or(u8::MAX)));
        }
    }
    Some((wide, pixels))
}

struct Entry {
    source: Source,
    image: Arc<RenderImage>,
    weight: u64,
    /// Where it was drawn last, and in which frame there.
    seen: (WindowId, u64),
}

/// The pictures in memory, the latest used last.
#[derive(Default)]
struct Kept {
    entries: VecDeque<Entry>,
    /// The last frame with a picture in every window.
    frames: HashMap<WindowId, u64>,
    /// A frame that is being drawn now.
    drawing: Option<WindowId>,
}

impl Global for Kept {}

impl Kept {
    /// Notes that a picture is drawn. Returns whether it is the first one in
    /// this frame.
    fn see(&mut self, source: Source, image: &Arc<RenderImage>, window: WindowId) -> bool {
        let is_first = self.drawing != Some(window);
        let frame = self.frames.entry(window).or_default();
        if is_first {
            self.drawing = Some(window);
            *frame += 1;
        }
        let seen = (window, *frame);
        let old = self.entries.iter().rposition(|it| it.image == *image);
        let entry = match old.and_then(|ix| self.entries.remove(ix)) {
            Some(entry) => Entry { seen, ..entry },
            None => Entry {
                source,
                image: image.clone(),
                weight: weight(image),
                seen,
            },
        };
        self.entries.push_back(entry);
        is_first
    }

    /// Ends the frame, and takes out what is too much and not on screen.
    fn take_unused(&mut self, most: u64) -> Vec<Entry> {
        self.drawing = None;
        let mut memory: u64 = self.entries.iter().map(|it| it.weight).sum();
        let (mut stay, mut old) = (VecDeque::new(), Vec::new());
        for entry in self.entries.drain(..) {
            let is_shown = self.frames.get(&entry.seen.0) == Some(&entry.seen.1);
            if memory > most && !is_shown {
                memory -= entry.weight;
                old.push(entry);
            } else {
                stay.push_back(entry);
            }
        }
        self.entries = stay;
        old
    }
}

fn weight(image: &RenderImage) -> u64 {
    let frames = 0..image.frame_count();
    frames
        .map(|ix| image.as_bytes(ix).map_or(0, <[u8]>::len) as u64)
        .sum()
}

/// The picture in a file, as large as it stands among other things. The view
/// on screen is drawn again once it is there.
pub fn picture(file: &Attachment, window: &mut Window, cx: &mut App) -> Shown {
    load(file, SMALL, window, cx)
}

/// The picture in a file for a place of its own. Until that is there, it is the
/// small one.
pub fn large_picture(file: &Attachment, window: &mut Window, cx: &mut App) -> Shown {
    let small = picture(file, window, cx);
    let has_more = matches!(&small, Shown::Ready(image)
        if image.frame_count() == 1 && longest_side(image) == SMALL);
    if !has_more {
        return small;
    }
    match load(file, LARGE, window, cx) {
        Shown::Ready(image) => Shown::Ready(image),
        Shown::Loading | Shown::Failed(_) => small,
    }
}

fn longest_side(image: &RenderImage) -> usize {
    let shape = image.size(0);
    usize::try_from(shape.width.0.max(shape.height.0)).unwrap_or(0)
}

fn load(file: &Attachment, longest: usize, window: &mut Window, cx: &mut App) -> Shown {
    let source = Source {
        file: file.clone(),
        longest,
    };
    match window.use_asset::<Loader>(&source, cx) {
        None => {
            let coming = &mut cx.default_global::<Missed>().coming;
            if is_on_server(file) && coming.iter().all(|it| !it.is(&source)) {
                coming.push(source);
            }
            Shown::Loading
        }
        Some(Err(problem)) => {
            let missed = cx.default_global::<Missed>();
            missed.coming.retain(|it| !it.is(&source));
            let missed = &mut missed.over;
            if problem == FileProblem::Offline && missed.iter().all(|it| !it.is(&source)) {
                missed.push(source);
            }
            Shown::Failed(problem)
        }
        Some(Ok(image)) => {
            let coming = &mut cx.default_global::<Missed>().coming;
            coming.retain(|it| !it.is(&source));
            keep(source, &image, window, cx);
            Shown::Ready(image)
        }
    }
}

/// Pictures that a server did not bring. They are asked for again once it
/// answers, or when somebody wants that.
#[derive(Default)]
struct Missed {
    over: Vec<Source>,
    /// Asked for, without an answer that was shown.
    coming: Vec<Source>,
}

impl Global for Missed {}

impl Source {
    fn is(&self, other: &Self) -> bool {
        (self.file.id, self.longest) == (other.file.id, other.longest)
    }
}

/// Asks again for every picture that did not come.
pub fn retry_pictures(cx: &mut App) {
    let missed = std::mem::take(&mut cx.default_global::<Missed>().over);
    for source in &missed {
        cx.remove_asset::<Loader>(source);
    }
    if !missed.is_empty() {
        cx.refresh_windows();
    }
}

/// Somebody else brings them now. An answer of the one before says nothing.
pub(super) fn ask_anew(cx: &mut App) {
    let missed = cx.default_global::<Missed>();
    let coming = std::mem::take(&mut missed.coming);
    missed.over.extend(coming);
    retry_pictures(cx);
}

/// The same for one of them.
pub fn retry_picture(id: FileId, cx: &mut App) {
    let missed = &mut cx.default_global::<Missed>().over;
    let gone: Vec<_> = missed.extract_if(.., |it| it.file.id == id).collect();
    for source in &gone {
        cx.remove_asset::<Loader>(source);
    }
    cx.refresh_windows();
}

/// Lets go of every picture in memory. What is still on screen comes again.
pub fn forget_pictures(cx: &mut App) {
    let entries = std::mem::take(&mut cx.default_global::<Kept>().entries);
    for old in entries {
        cx.remove_asset::<Loader>(&old.source);
        cx.drop_image(old.image, None);
    }
    cx.refresh_windows();
}

fn keep(source: Source, image: &Arc<RenderImage>, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    if !cx.default_global::<Kept>().see(source, image, id) {
        return;
    }
    // Only after the frame it is known what is on screen.
    window.defer(cx, |window, cx| {
        let open = cx.windows();
        let kept = cx.default_global::<Kept>();
        kept.frames
            .retain(|id, _| open.iter().any(|window| window.window_id() == *id));
        for old in kept.take_unused(MOST_MEMORY) {
            cx.remove_asset::<Loader>(&old.source);
            cx.drop_image(old.image, Some(window));
        }
    });
}

/// How large a picture is, in its own pixels.
#[allow(
    clippy::cast_precision_loss,
    reason = "a side of a picture is far below the limit of f32"
)]
pub fn picture_size(image: &RenderImage) -> Size<f32> {
    let shape = image.size(0);
    size(shape.width.0 as f32, shape.height.0 as f32)
}

/// Which frame of a moving picture is shown, and the wait for the next one.
#[derive(Default)]
struct Player {
    frame: usize,
    next: Option<Task<()>>,
    /// Someone pressed play although pictures stand still.
    is_wanted: bool,
}

/// A picture that fills its place. A moving one plays only while it can be
/// seen, and only if animations are allowed. Otherwise it has a play button.
#[derive(IntoElement)]
pub struct PictureView {
    id: SharedString,
    image: Arc<RenderImage>,
    corner: Pixels,
    is_cut: bool,
    has_controls: bool,
}

impl PictureView {
    pub fn new(id: impl Into<SharedString>, image: Arc<RenderImage>) -> Self {
        Self {
            id: id.into(),
            image,
            corner: px(0.),
            is_cut: false,
            has_controls: true,
        }
    }

    pub fn corner(mut self, corner: Pixels) -> Self {
        self.corner = corner;
        self
    }

    /// Fills the whole place and loses what stands out, instead of fitting in.
    pub fn cut(mut self) -> Self {
        self.is_cut = true;
        self
    }

    /// Always still and without a button, for a small preview.
    pub fn still(mut self) -> Self {
        self.has_controls = false;
        self
    }
}

impl RenderOnce for PictureView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let place = div().relative().size_full();
        let (image, corner, is_cut) = (self.image, self.corner, self.is_cut);
        let is_moving = image.frame_count() > 1 && self.has_controls;
        if !is_moving {
            return place.child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| paint(image, 0, bounds, corner, is_cut, window),
                )
                .size_full(),
            );
        }
        let player = window.use_keyed_state(self.id.clone(), cx, |_, _| Player::default());
        let is_allowed = !cx.reduce_motion();
        let Player {
            frame, is_wanted, ..
        } = *player.read(cx);
        let frame = frame % image.frame_count();
        let plays = is_allowed || is_wanted;
        let wait = Duration::from(image.delay(frame)).max(Duration::from_millis(20));
        let playing = player.clone();
        let button = (!is_allowed).then(|| {
            let (icon, label) = if is_wanted {
                (gpui_kit::component::IconName::Pause, "files.pause")
            } else {
                (gpui_kit::component::IconName::Play, "files.play")
            };
            Button::new(SharedString::from(format!("{}-play", self.id)))
                .secondary()
                .small()
                .icon(icon)
                .accessibility_label(text(label))
                .tooltip(text(label))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    player.update(cx, |player, cx| {
                        player.is_wanted = !player.is_wanted;
                        player.next = None;
                        cx.notify();
                    });
                })
        });
        place
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        paint(image, frame, bounds, corner, is_cut, window);
                        let seen = bounds.intersect(&window.content_mask().bounds);
                        let is_seen = seen.size.width > px(0.) && seen.size.height > px(0.);
                        if plays && is_seen && window.is_window_active() {
                            playing.update(cx, |player, cx| player.wait(frame, wait, cx));
                        }
                    },
                )
                .size_full(),
            )
            .when_some(button, |place, button| {
                place.child(
                    div()
                        .id(SharedString::from(format!("{}-controls", self.id)))
                        .test_support()
                        .absolute()
                        .bottom_2()
                        .left_2()
                        .rounded(rems(0.625))
                        .raised(cx)
                        .child(button),
                )
            })
    }
}

impl Player {
    /// Shows the next frame after a while. Whoever paints it waits again, so
    /// nothing runs once the picture is out of sight.
    fn wait(&mut self, frame: usize, wait: Duration, cx: &mut gpui_kit::Context<Self>) {
        if self.next.is_some() {
            return;
        }
        self.next = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            // An error means the picture is gone.
            _ = this.update(cx, |this, cx| {
                this.frame = frame + 1;
                this.next = None;
                cx.notify();
            });
        }));
    }
}

fn paint(
    image: Arc<RenderImage>,
    frame: usize,
    bounds: Bounds<Pixels>,
    corner: Pixels,
    is_cut: bool,
    window: &mut Window,
) {
    let shape = picture_size(&image);
    let (wide, high) = (
        bounds.size.width / px(shape.width),
        bounds.size.height / px(shape.height),
    );
    let scale = if is_cut {
        wide.max(high)
    } else {
        wide.min(high)
    };
    let fitted = Bounds::centered_at(
        bounds.center(),
        size(px(shape.width * scale), px(shape.height * scale)),
    );
    let clip = if is_cut { bounds } else { fitted };
    let painted = window.paint_image(clip, fitted, Corners::all(corner), image, frame, false);
    if let Err(error) = painted {
        eprintln!("a picture could not be painted: {error}");
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::SvgRenderer;
    use inupm_domain::{FileId, FileSource};

    use super::*;

    fn decode(image: &Image) -> Arc<RenderImage> {
        let renderer = SvgRenderer::new(Arc::new(()));
        image.to_image_data(renderer).expect("a picture")
    }

    /// Red on the left, clear on the right.
    fn picture_of(width: usize, height: usize) -> Arc<RenderImage> {
        let header = format!(
            "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH 4\nMAXVAL 255\n\
             TUPLTYPE RGB_ALPHA\nENDHDR\n"
        );
        let row = (0..width).flat_map(|x| {
            if x < width / 2 {
                [200, 20, 10, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        let row: Vec<u8> = row.collect();
        let mut file = header.into_bytes();
        file.extend(row.repeat(height));
        decode(&Image::from_bytes(ImageFormat::Pnm, file))
    }

    fn source(id: u64) -> Source {
        let file = Attachment {
            id: FileId(id),
            name: "foto.jpg".into(),
            size: 1,
            source: FileSource::Bytes(Arc::from([0_u8])),
        };
        Source {
            file,
            longest: SMALL,
        }
    }

    #[test]
    fn a_large_picture_takes_little_memory_and_looks_the_same() {
        let photo = picture_of(4_000, 3_000);
        let small = decode(&reduced(&photo, SMALL).expect("it is too large"));

        assert_eq!(picture_size(&small), size(1_024., 768.));
        assert!(weight(&small) * 15 < weight(&photo));
        let bytes = small.as_bytes(0).expect("a frame");
        // Blue, green, red, and how solid it is.
        assert_eq!(bytes[..4], [10, 20, 200, 255]);
        assert_eq!(bytes[1_023 * 4..1_024 * 4], [0, 0, 0, 0]);
        assert!(reduced(&small, SMALL).is_none());

        // A strip keeps at least one row.
        let strip = decode(&reduced(&picture_of(5_000, 2), SMALL).expect("too long"));
        assert_eq!(picture_size(&strip), size(1_024., 1.));
    }

    #[test]
    fn only_pictures_out_of_sight_are_let_go() {
        let (chat, other) = (WindowId::from(1_u64), WindowId::from(2_u64));
        let images: Vec<_> = (0..4).map(|_| picture_of(10, 10)).collect();
        let mut kept = Kept::default();
        let mut draw = |window, shown: &[u64], most| -> Vec<u64> {
            for id in shown {
                let image = &images[usize::try_from(*id).expect("a small number")];
                kept.see(source(*id), image, window);
            }
            let old = kept.take_unused(most).into_iter();
            old.map(|it| it.source.file.id.0).collect()
        };

        // Together they are too much, but all are on screen.
        assert_eq!(draw(chat, &[0, 1, 2], 800), Vec::<u64>::new());
        assert_eq!(draw(chat, &[0, 1, 2], 800), Vec::<u64>::new());
        // Another window shows one more, and nothing here is gone.
        assert_eq!(draw(other, &[3], 800), Vec::<u64>::new());
        // Two scrolled away. The one used longest ago makes room.
        assert_eq!(draw(chat, &[2], 1_200), [0]);
        assert_eq!(draw(chat, &[2], 0), [1]);
    }
}
