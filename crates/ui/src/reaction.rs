use std::{collections::HashMap, sync::Arc};

use gpui_kit::{
    App, Global, IntoElement, ParentElement, RenderImage, RenderOnce, SharedString, Styled, Window,
    div, img, rems,
};
use inupm_domain::{ReactionKind, Workspace};

use crate::{EmojiGlyph, emoji_label, text};

pub fn reaction_label(kind: &ReactionKind, data: &Workspace) -> SharedString {
    text(match kind {
        ReactionKind::Emoji(emoji) => return emoji_label(emoji, data),
        ReactionKind::Agree => "reaction.agree",
        ReactionKind::Love => "reaction.love",
        ReactionKind::Done => "reaction.done",
        ReactionKind::Seen => "reaction.seen",
        ReactionKind::Celebrate => "reaction.celebrate",
        ReactionKind::Funny => "reaction.funny",
    })
}

/// Sharp up to 24 points on a display with two pixels per point.
const SCALE: f32 = 1.;

/// Original drawings on a square of 24, in the style of the characters. An
/// emoji has none.
fn svg(kind: &ReactionKind) -> Option<String> {
    let shapes = match kind {
        ReactionKind::Emoji(_) => return None,
        ReactionKind::Agree => {
            r##"<path d="M7.500 11.200 11 4.200q.6-1.400 2-1.200 2.200.4 1.900 2.900l-.6 3.300h4.500q2.500 0 2.200 2.400l-1 6.200q-.5 2.700-3.300 2.700H7.500z" fill="#F6BE54"/><path d="M14.300 9.200h4.500q2.500 0 2.200 2.400l-.2 1.200q-2.600-1.400-7-1.200z" fill="#FBD484"/><path d="M15.500 13.600h5.100M15 16.400h5.100" stroke="#DB9A2E" stroke-width="1.100" stroke-linecap="round"/><rect x="2.800" y="10.600" width="5.400" height="10.400" rx="1.700" fill="#4A72E8"/><circle cx="5.500" cy="18" r=".9" fill="#fff" fill-opacity=".8"/>"##
        }
        ReactionKind::Love => {
            r##"<path d="M12 20.800Q2.600 14.600 2.600 8.900q0-4.900 4.700-5.200 3.100-.1 4.700 2.900 1.600-3 4.700-2.900 4.700.3 4.700 5.200 0 5.700-9.400 11.900z" fill="#E9566B"/><path d="M12 20.800q9.400-6.200 9.400-11.900 0-1.900-.8-3.200.2 7.600-11 13.300 1.100.9 2.400 1.800z" fill="#C83E55"/><path d="M5.200 9q0-2.500 2.300-2.800" fill="none" stroke="#fff" stroke-opacity=".75" stroke-width="1.500" stroke-linecap="round"/>"##
        }
        ReactionKind::Done => {
            r##"<rect x="3" y="3" width="18" height="18" rx="5.500" fill="#2FA36B"/><path d="M3 15.500q9 3.500 18-4v4q0 5.500-5.500 5.500h-7q-5.500 0-5.500-5.500z" fill="#22875A"/><path d="m7.800 12.300 3 3 5.600-6.200" fill="none" stroke="#fff" stroke-width="2.400" stroke-linecap="round" stroke-linejoin="round"/>"##
        }
        ReactionKind::Seen => {
            r##"<g fill="#fff" stroke="#6B6780" stroke-width="1.200"><ellipse cx="7.400" cy="12" rx="4.500" ry="6.300"/><ellipse cx="16.600" cy="12" rx="4.500" ry="6.300"/></g><g fill="#2B2530"><ellipse cx="9" cy="12.800" rx="2.300" ry="3.200"/><ellipse cx="18.200" cy="12.800" rx="2.300" ry="3.200"/></g><g fill="#fff"><circle cx="9.700" cy="11.500" r=".8"/><circle cx="18.900" cy="11.500" r=".8"/></g>"##
        }
        ReactionKind::Celebrate => {
            r##"<path d="m8.200 8.400 7.400 7.400L4.700 20.700q-1.700.6-1.400-1.400z" fill="#F6BE54"/><path d="m6.700 12.200 5.100 5.300-3 1.300-3.300-3.600z" fill="#7A5AE0"/><ellipse cx="11.900" cy="12.100" rx="1.900" ry="5.200" transform="rotate(-45 11.900 12.100)" fill="#DB9A2E"/><path d="M12.500 8.400q2-2.200.6-5M15.800 11.700q2.200-1.800 5-.4" fill="none" stroke="#E9566B" stroke-width="1.500" stroke-linecap="round"/><circle cx="18.400" cy="5.600" r="1.500" fill="#4A72E8"/><circle cx="8.300" cy="4.300" r="1.100" fill="#2FA36B"/><circle cx="19.700" cy="15.700" r="1.100" fill="#2FA36B"/><path d="m15.200 7.600 1-1.600" stroke="#7A5AE0" stroke-width="1.500" stroke-linecap="round"/>"##
        }
        ReactionKind::Funny => {
            r##"<circle cx="12" cy="12" r="9.200" fill="#F9CB62"/><path d="M21 10.200a9.200 9.200 0 0 1-17.300 5.900q8.800 3.800 17.300-5.900z" fill="#EDB23F"/><path d="M6.500 10q1.600-2.200 3.400 0M14.100 10q1.800-2.200 3.400 0" fill="none" stroke="#3B3036" stroke-width="1.400" stroke-linecap="round"/><path d="M7 12.800h10q-.4 5.300-5 5.300t-5-5.300z" fill="#5A2C36"/><path d="M9 16.700q3-2.300 6 0-1.200 1.400-3 1.400t-3-1.400z" fill="#E9566B"/>"##
        }
    };
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">{shapes}</svg>"#
    ))
}

/// Rasters, made the first time each is shown.
#[derive(Default)]
struct Drawings(HashMap<ReactionKind, Option<Arc<RenderImage>>>);

impl Global for Drawings {}

/// A reaction as it is drawn. Its name must be available next to it, because
/// the drawing has none.
#[derive(IntoElement)]
pub struct ReactionGlyph {
    kind: ReactionKind,
    emoji: Option<EmojiGlyph>,
    size: f32,
}

impl ReactionGlyph {
    /// `size` is in rem.
    pub fn new(kind: &ReactionKind, size: f32, data: &Workspace) -> Self {
        let emoji = match kind {
            ReactionKind::Emoji(emoji) => Some(EmojiGlyph::new(emoji, size, data)),
            _ => None,
        };
        Self {
            kind: kind.clone(),
            emoji,
            size,
        }
    }
}

impl RenderOnce for ReactionGlyph {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(emoji) = self.emoji {
            return emoji.into_any_element();
        }
        let renderer = cx.svg_renderer();
        let drawings = &mut cx.default_global::<Drawings>().0;
        let drawing = drawings.entry(self.kind).or_insert_with_key(|kind| {
            renderer
                .render_single_frame(svg(kind)?.as_bytes(), SCALE)
                .inspect_err(|error| eprintln!("{kind:?} could not be drawn: {error}"))
                .ok()
        });
        div()
            .flex_none()
            .size(rems(self.size))
            .children(drawing.clone().map(|image| img(image).size_full()))
            .into_any_element()
    }
}
