use std::{ops::Range, rc::Rc, sync::Arc};

use gpui_kit::{
    AnyElement, App, Bounds, FontStyle, FontWeight, HighlightStyle, Hsla, IntoElement,
    ParentElement, RenderImage, RenderOnce, SharedString, StrikethroughStyle, Styled, StyledText,
    Window, canvas, combine_highlights,
    component::{ActiveTheme, h_flex, v_flex},
    div, point,
    prelude::FluentBuilder,
    px, rems, size,
};
use inupm_domain::{
    EmojiId, Picture, Query, Workspace,
    markup::{self, Block, BlockKind, Bullet, Look},
};
use inupm_ui::{TypeScale, app_tokens, emoji_picture, found_style, found_text, paint_picture};

/// Stands in the text where a picture is painted. Its joiners keep it from
/// being trimmed or broken.
const HOLE: &str = "\u{2060}\u{2001}\u{2060}\u{2004}\u{2060}";
/// How wide the two spaces are, in the size of the letters.
const HOLE_WIDTH: f32 = 4. / 3.;
/// Where the space starts inside a hole.
const HOLE_START: usize = '\u{2060}'.len_utf8();

/// The text of a message or a comment, with its formats, mentions, and the
/// emoji of the company.
#[derive(IntoElement)]
pub struct MessageText {
    blocks: Vec<Part>,
    pictures: Vec<(EmojiId, Picture)>,
    note: Option<SharedString>,
    is_on_card: bool,
    find: Option<Rc<Query>>,
}

/// A block and whom it calls.
struct Part {
    block: Block,
    mentions: Vec<Range<usize>>,
}

impl MessageText {
    pub fn new(body: &str, data: &Workspace) -> Self {
        let (body, pictures) = cut_holes(body, data);
        let blocks = markup::parse(&body).into_iter().map(|block| {
            let mentions = data.mentions(&block.text).into_iter();
            Part {
                mentions: mentions.map(|(range, _)| range).collect(),
                block,
            }
        });
        Self {
            blocks: blocks.collect(),
            pictures,
            note: None,
            is_on_card: false,
            find: None,
        }
    }

    /// For text on the page itself instead of in a bubble.
    pub fn on_card(mut self) -> Self {
        self.is_on_card = true;
        self
    }

    /// Marks the words of a search.
    pub fn find(mut self, query: Option<Rc<Query>>) -> Self {
        self.find = query;
        self
    }

    /// A quiet remark at the end of the text.
    pub fn note(mut self, note: Option<SharedString>) -> Self {
        self.note = note;
        self
    }
}

impl RenderOnce for MessageText {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let images = self.pictures.iter();
        let images: Vec<_> = images
            .map(|(id, picture)| emoji_picture(*id, picture, cx))
            .collect();
        let mut images = images.into_iter();
        let blocks = self.blocks;
        let find = self.find.as_deref();
        // Code needs to stand out from what is behind it.
        let code = if self.is_on_card {
            cx.theme().muted
        } else {
            cx.theme().background
        };
        let last = blocks.len() - 1;
        let is_code_last = blocks[last].block.kind == BlockKind::Code;
        let mut note = self.note;
        let mut previous = None;
        let mut rows = Vec::with_capacity(blocks.len() + 1);
        for (ix, part) in blocks.into_iter().enumerate() {
            let kind = part.block.kind;
            let holes = part.block.text.matches(HOLE).count();
            let images = images.by_ref().take(holes).collect();
            // On the last line, where it needs no space of its own.
            let ending = if ix == last && !is_code_last {
                note.take()
            } else {
                None
            };
            let is_item = |kind| matches!(kind, BlockKind::Item { .. });
            let gap = match previous {
                None => 0.,
                Some(previous) if is_item(previous) && is_item(kind) => 0.125,
                Some(_) => 0.5,
            };
            rows.push(div().max_w_full().pt(rems(gap)).child(row(
                part,
                images,
                ending,
                (code, find),
                cx,
            )));
            previous = Some(kind);
        }
        rows.extend(note.map(|note| {
            div()
                .pt_1()
                .text_color(cx.theme().muted_foreground)
                .child(note)
        }));
        v_flex()
            .max_w_full()
            .items_start()
            .type_message()
            .children(rows)
    }
}

fn row(
    part: Part,
    images: Vec<Option<Arc<RenderImage>>>,
    note: Option<SharedString>,
    (code, find): (Hsla, Option<&Query>),
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let kind = part.block.kind;
    if kind == BlockKind::Code {
        return code_block(part.block.text, code, find, cx);
    }
    let holes = part.block.text.match_indices(HOLE);
    let holes = holes.map(|(at, _)| at + HOLE_START).zip(images).collect();
    let text = with_images(styled(part, note, code, find, cx), holes);
    match kind {
        BlockKind::Item { bullet, level } => {
            let bullet = match (bullet, find) {
                (Bullet::Dot, _) => "•".into_any_element(),
                (Bullet::Number(number), Some(query)) => {
                    found_text(format!("{number}."), query, cx).into_any_element()
                }
                (Bullet::Number(number), None) => format!("{number}.").into_any_element(),
            };
            h_flex()
                .max_w_full()
                .items_start()
                .gap_2()
                .pl(rems(f32::from(level) * 1.25))
                .child(
                    div()
                        .flex_none()
                        .min_w(rems(1.))
                        .tabular()
                        .text_color(theme.muted_foreground)
                        .child(bullet),
                )
                .child(div().min_w_0().child(text))
                .into_any_element()
        }
        _ => text,
    }
}

fn code_block(text: String, code: Hsla, find: Option<&Query>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .max_w_full()
        .px_3()
        .py_2()
        .rounded(rems(0.625))
        .border_1()
        .border_color(theme.border)
        .bg(code)
        .font_family(theme.mono_font_family.clone())
        .text_size(rems(0.8125))
        .line_height(rems(1.25))
        .map(|code| match find {
            Some(query) => code.child(found_text(text, query, cx)),
            None => code.child(SharedString::from(text)),
        })
        .into_any_element()
}

/// Paints pictures over the holes of a text, after it knows its lines.
fn with_images(text: StyledText, holes: Vec<(usize, Option<Arc<RenderImage>>)>) -> AnyElement {
    /// Side of a picture, in the size of the letters.
    const SIDE: f32 = 1.3;
    if holes.is_empty() {
        return text.into_any_element();
    }
    let layout = text.layout().clone();
    let paint = move |_, (), window: &mut Window, _: &mut App| {
        for (at, image) in holes {
            let (Some(corner), Some(image)) = (layout.position_for_index(at), image) else {
                continue;
            };
            let wide = window.text_style().font_size.to_pixels(window.rem_size());
            let center = point(
                corner.x + wide * (HOLE_WIDTH / 2.),
                corner.y + layout.line_height() / 2.,
            );
            let bounds = Bounds::centered_at(center, size(wide * SIDE, wide * SIDE));
            paint_picture(image, bounds, window);
        }
    };
    div()
        .relative()
        .max_w_full()
        .child(text)
        .child(canvas(|_, _, _| {}, paint).absolute().inset_0())
        .into_any_element()
}

/// Puts a hole where the text names an emoji of the company. Code stays as it
/// was typed.
fn cut_holes(body: &str, data: &Workspace) -> (String, Vec<(EmojiId, Picture)>) {
    let mut text = String::with_capacity(body.len());
    let mut pictures = Vec::new();
    let mut from = 0;
    for (range, id) in data.custom_emoji_in(body) {
        let Some(emoji) = data.any_custom_emoji(id) else {
            continue;
        };
        if is_in_code(body, range.start) {
            continue;
        }
        text.push_str(&body[from..range.start]);
        text.push_str(HOLE);
        from = range.end;
        pictures.push((id, emoji.picture.clone()));
    }
    text.push_str(&body[from..]);
    (text, pictures)
}

fn is_in_code(body: &str, at: usize) -> bool {
    let (before, after) = body.split_at(at);
    if before.matches("```").count() % 2 == 1 && after.contains("```") {
        return true;
    }
    let line = before.rsplit('\n').next().unwrap_or_default();
    let rest = after.split('\n').next().unwrap_or_default();
    line.matches('`').count() % 2 == 1 && rest.contains('`')
}

/// How the name of someone who is called stands out.
pub fn mention_style(cx: &App) -> HighlightStyle {
    let mention = app_tokens(cx).mention;
    HighlightStyle {
        color: Some(mention.ink),
        background_color: Some(mention.fill),
        font_weight: Some(FontWeight::MEDIUM),
        ..HighlightStyle::default()
    }
}

/// How a format looks. `code` is behind code.
pub fn look_style(look: Look, code: Hsla) -> HighlightStyle {
    match look {
        Look::Code => HighlightStyle {
            background_color: Some(code),
            ..HighlightStyle::default()
        },
        Look::Text(emphasis) => HighlightStyle {
            font_weight: emphasis.bold.then_some(FontWeight::SEMIBOLD),
            font_style: emphasis.italic.then_some(FontStyle::Italic),
            strikethrough: emphasis.struck.then(|| StrikethroughStyle {
                thickness: px(1.),
                color: None,
            }),
            ..HighlightStyle::default()
        },
    }
}

fn styled(
    part: Part,
    note: Option<SharedString>,
    code: Hsla,
    find: Option<&Query>,
    cx: &App,
) -> StyledText {
    let theme = cx.theme();
    let Part { block, mentions } = part;
    let Block {
        mut text, looks, ..
    } = block;
    let codes: Vec<_> = looks
        .iter()
        .filter(|(_, look)| *look == Look::Code)
        .map(|(range, _)| (range.clone(), theme.mono_font_family.clone()))
        .collect();
    let mentions: Vec<_> = mentions
        .into_iter()
        .filter(|range| {
            let is_apart =
                |(code, _): &(Range<usize>, _)| range.end <= code.start || code.end <= range.start;
            codes.iter().all(is_apart)
        })
        .map(|range| (range, mention_style(cx)))
        .collect();
    let looks = looks.into_iter();
    let looks = looks.map(|(range, look)| (range, look_style(look, code)));
    let mut highlights: Vec<_> = combine_highlights(mentions, looks).collect();
    if let Some(query) = find {
        highlights = mark_found(highlights, &query.ranges(&text), found_style(cx));
    }
    if let Some(note) = note {
        let end = text.len();
        text.push(' ');
        text.push_str(&note);
        let style = HighlightStyle {
            color: Some(theme.muted_foreground),
            ..HighlightStyle::default()
        };
        highlights.push((end..text.len(), style));
    }
    StyledText::new(text)
        .with_highlights(highlights)
        .with_font_family_overrides(codes)
}

/// Adds the marks of a search over the other styles.
fn mark_found(
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    found: &[Range<usize>],
    style: HighlightStyle,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let marks = found.iter().map(|range| (range.clone(), style));
    combine_highlights(highlights, marks)
        .map(|(part, look)| {
            // Combining cuts at every edge but does not say which background
            // stays, so the parts inside a found word get theirs again.
            let is_found = found
                .iter()
                .any(|range| range.start <= part.start && part.end <= range.end);
            let look = if is_found {
                look.highlight(style)
            } else {
                look
            };
            (part, look)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use gpui_kit::{HighlightStyle, black, white};

    use inupm_domain::mock;

    use super::{HOLE, cut_holes, mark_found};

    #[test]
    fn a_found_word_is_marked_over_any_other_background() {
        let filled = |color| HighlightStyle {
            background_color: Some(color),
            ..HighlightStyle::default()
        };
        // The outcome of combining depends on how many styles come before.
        for (before, earlier) in (0..8).flat_map(|a| (0..8).map(move |b| (a, b))) {
            let mut styles: Vec<_> = (0..before)
                .map(|ix| (ix * 2..ix * 2 + 1, HighlightStyle::default()))
                .collect();
            styles.push((30..40, filled(black())));
            let mut found: Vec<_> = (0..earlier).map(|ix| ix * 2..ix * 2 + 1).collect();
            found.push(31..35);

            let marked = mark_found(styles, &found, filled(white()));

            let background = |at: usize| {
                let mut parts = marked.iter().filter(|(range, _)| range.contains(&at));
                parts.next().and_then(|(_, style)| style.background_color)
            };
            let case = format!("{before} styles and {earlier} words before");
            assert_eq!(background(30), Some(black()), "{case}");
            assert_eq!(background(33), Some(white()), "{case}");
            assert_eq!(background(36), Some(black()), "{case}");
        }
    }

    #[test]
    fn a_picture_takes_the_place_of_its_name_except_in_code() {
        let data = mock::workspace();
        let name = &data.custom_emoji()[0].name;
        let cut = |body: String| cut_holes(&body, &data);
        let (text, pictures) = cut(format!(":{name}: masuk :{name}:"));
        assert_eq!(text, format!("{HOLE} masuk {HOLE}"));
        assert_eq!(pictures.len(), 2);
        for code in [
            format!("ketik `:{name}:` ya"),
            format!("```\n:{name}:\n```"),
        ] {
            assert_eq!(cut(code.clone()), (code, vec![]));
        }
        // One mark alone starts no code.
        assert_eq!(cut(format!("` :{name}:")).1.len(), 1);
    }
}
