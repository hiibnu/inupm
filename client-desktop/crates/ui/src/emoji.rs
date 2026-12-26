//! Emoji that people choose. The known ones are letters of the system font,
//! those that the company added are pictures.

mod png;

use std::{collections::HashMap, sync::Arc};

use gpui_kit::{
    App, Bounds, Corners, Global, Image, ImageFormat, IntoElement, ParentElement, Pixels,
    RenderImage, RenderOnce, SharedString, Styled, Window, canvas, div, px, rems, size,
};
use inupm_domain::{
    Emoji, EmojiId, EmojiProblem, Picture, PictureFormat, Workspace, known_emoji_named,
};

use crate::{Locale, files::small_pixels, moving::that_fits};

/// Pictures by emoji, decoded the first time each is shown.
#[derive(Default)]
struct Pictures(HashMap<EmojiId, Known>);

struct Known {
    /// One from a server can come later, and is another one then.
    of: Arc<[u8]>,
    image: Option<Arc<RenderImage>>,
}

impl Global for Pictures {}

fn decode(picture: &Picture, cx: &App) -> Option<Arc<RenderImage>> {
    let format = match picture.format {
        PictureFormat::Png => ImageFormat::Png,
        PictureFormat::Jpeg => ImageFormat::Jpeg,
        PictureFormat::Gif => ImageFormat::Gif,
        PictureFormat::Webp => ImageFormat::Webp,
        PictureFormat::Svg => ImageFormat::Svg,
    };
    let bytes = that_fits(format, picture.bytes.to_vec(), MOST_MOVING)?;
    Image::from_bytes(format, bytes)
        .to_image_data(cx.svg_renderer())
        .inspect_err(|error| eprintln!("a picture could not be read: {error}"))
        .ok()
}

/// All frames of one emoji. Beyond that it stands still.
const MOST_MOVING: u64 = 32 * 1024 * 1024;
/// Pixels along an emoji that goes to a server.
const LONGEST: usize = 128;
/// A server refuses a picture that is longer than this.
const MOVING_SIDE: i32 = 1024;

/// The same picture for others: small, and without anything else that was in
/// the file, such as a place. Only a GIF that moves stays as it is.
pub fn emoji_for_others(picture: &Picture, cx: &App) -> Result<Picture, EmojiProblem> {
    let image = decode(picture, cx).ok_or(EmojiProblem::NoPicture)?;
    if image.frame_count() > 1 && picture.format == PictureFormat::Gif {
        let shape = image.size(0);
        let side = shape.width.0.max(shape.height.0);
        return if side <= MOVING_SIDE {
            Ok(picture.clone())
        } else {
            Err(EmojiProblem::TooLarge)
        };
    }
    let (width, pixels) = small_pixels(&image, LONGEST).ok_or(EmojiProblem::NoPicture)?;
    let width = u32::try_from(width).map_err(|_| EmojiProblem::TooLarge)?;
    Picture::read(png::png(width, &pixels))
}

/// Whether a file holds what its first bytes promise.
pub fn can_draw(picture: &Picture, cx: &App) -> bool {
    decode(picture, cx).is_some()
}

/// The decoded picture of a custom emoji.
pub fn emoji_picture(id: EmojiId, picture: &Picture, cx: &mut App) -> Option<Arc<RenderImage>> {
    if picture.is_blank() {
        return None;
    }
    if let Some(known) = cx.default_global::<Pictures>().0.get(&id)
        && Arc::ptr_eq(&known.of, &picture.bytes)
    {
        return known.image.clone();
    }
    let image = decode(picture, cx);
    let known = Known {
        of: picture.bytes.clone(),
        image: image.clone(),
    };
    cx.default_global::<Pictures>().0.insert(id, known);
    image
}

/// Paints a picture as large as fits, without changing its shape. Only the
/// first frame of a moving one, because an idle window paints nothing.
pub fn paint_picture(image: Arc<RenderImage>, bounds: Bounds<Pixels>, window: &mut Window) {
    let shape = image.size(0).to_pixels(1.).max(&size(px(1.), px(1.)));
    let scale = (bounds.size.width / shape.width).min(bounds.size.height / shape.height);
    let fitted = Bounds::centered_at(
        bounds.center(),
        size(shape.width * scale, shape.height * scale),
    );
    let painted = window.paint_image(fitted, fitted, Corners::default(), image, 0, false);
    if let Err(error) = painted {
        eprintln!("a picture could not be painted: {error}");
    }
}

/// What an emoji is called in the language of the interface.
pub fn emoji_label(emoji: &Emoji, data: &Workspace) -> SharedString {
    match emoji {
        Emoji::Plain(glyph) => {
            let is_english = Locale::current() == Locale::English;
            known_emoji_named(glyph).map_or_else(|| glyph.into(), |it| it.name(is_english).into())
        }
        Emoji::Custom(id) => {
            let emoji = data.any_custom_emoji(*id);
            emoji.map_or_default(|it| SharedString::from(&it.name))
        }
    }
}

/// How an emoji stands in a text.
pub fn emoji_text(emoji: &Emoji, data: &Workspace) -> String {
    match emoji {
        Emoji::Plain(glyph) => glyph.to_string(),
        Emoji::Custom(_) => format!(":{}:", emoji_label(emoji, data)),
    }
}

/// A picture that is not an emoji yet.
#[derive(IntoElement)]
pub struct PictureGlyph {
    picture: Picture,
    size: f32,
}

impl PictureGlyph {
    /// `size` is in rem.
    pub fn new(picture: Picture, size: f32) -> Self {
        Self { picture, size }
    }
}

impl RenderOnce for PictureGlyph {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shown = window.use_keyed_state("picture-glyph", cx, |_, _| None);
        let known = shown.read(cx).clone();
        let image = match known {
            Some((picture, image)) if picture == self.picture => image,
            _ => {
                let image = decode(&self.picture, cx);
                let next = (self.picture, image.clone());
                shown.update(cx, |shown, _| *shown = Some(next));
                image
            }
        };
        div()
            .flex_none()
            .size(rems(self.size))
            .children(image.map(painted))
    }
}

fn painted(image: Arc<RenderImage>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| paint_picture(image, bounds, window),
    )
    .size_full()
}

/// An emoji on its own. Its name must be available next to it.
#[derive(IntoElement)]
pub struct EmojiGlyph {
    shape: Shape,
    size: f32,
}

enum Shape {
    Letter(SharedString),
    Picture(EmojiId, Picture),
}

impl EmojiGlyph {
    /// `size` is in rem.
    pub fn new(emoji: &Emoji, size: f32, data: &Workspace) -> Self {
        let shape = match emoji {
            Emoji::Plain(glyph) => Shape::Letter(glyph.into()),
            Emoji::Custom(id) => data
                .any_custom_emoji(*id)
                .map_or(Shape::Letter(SharedString::default()), |it| {
                    Shape::Picture(*id, it.picture.clone())
                }),
        };
        Self { shape, size }
    }
}

impl RenderOnce for EmojiGlyph {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        /// The letters of the system font are wider than their size.
        const LETTER: f32 = 0.84;
        let square = div().flex_none().size(rems(self.size));
        match self.shape {
            Shape::Letter(glyph) => square
                .flex()
                .items_center()
                .justify_center()
                .text_size(rems(self.size * LETTER))
                .line_height(rems(self.size))
                .child(glyph),
            Shape::Picture(id, picture) => {
                let image = emoji_picture(id, &picture, cx);
                square.children(image.map(painted))
            }
        }
    }
}
