//! The moving pictures beside the emoji. They come with the app, so that
//! choosing one asks nobody outside.

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{ActiveTheme, h_flex, scroll::ScrollableElement, v_flex},
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{Attachment, FileId, NewFile};
use inupm_ui::{
    TypeScale,
    files::{PictureView, Shown, picture},
    switch_option, text, text_with,
};

use super::{CELL, EmojiEvent, EmojiPanel, SHOWN, Tab};

pub(super) const COLUMNS: usize = 3;
const GAP: f32 = 0.375;

pub(super) struct Gif {
    /// Where its name and its search words are in the texts.
    key: &'static str,
    file: &'static str,
    bytes: &'static [u8],
}

macro_rules! gif {
    ($key:literal, $file:literal) => {
        Gif {
            key: $key,
            file: concat!($file, ".gif"),
            bytes: include_bytes!(concat!("../../assets/gifs/", $file, ".gif")),
        }
    };
}

static GIFS: [Gif; 10] = [
    gif!("yes", "setuju"),
    gif!("thanks", "terima-kasih"),
    gif!("done", "beres"),
    gif!("party", "hore"),
    gif!("no", "tidak"),
    gif!("wait", "sebentar"),
    gif!("truck", "di-jalan"),
    gif!("coffee", "rehat"),
    gif!("morning", "selamat-pagi"),
    gif!("night", "selamat-malam"),
];

impl Gif {
    fn name(&self) -> SharedString {
        text(&format!("gif.{}", self.key))
    }

    fn fits(&self, typed: &str) -> bool {
        let words = text(&format!("gif.{}_words", self.key));
        let all = format!("{} {words}", self.name()).to_lowercase();
        let mut typed = typed.split_whitespace();
        typed.all(|part| all.split([' ', ',']).any(|word| word.starts_with(part)))
    }

    /// For the panel alone. Files that belong to someone count up from the
    /// other end.
    fn preview(&self, ix: usize) -> Attachment {
        let file = NewFile::from_bytes(self.file, self.bytes);
        Attachment {
            id: FileId(u64::MAX - ix as u64),
            name: file.name,
            size: file.size,
            source: file.source,
        }
    }
}

/// Everything that fits the typed words, as positions in the list.
pub(super) fn found(typed: &str) -> Vec<usize> {
    let typed = typed.to_lowercase();
    let all = GIFS.iter().enumerate();
    all.filter(|(_, gif)| gif.fits(&typed))
        .map(|(ix, _)| ix)
        .collect()
}

pub(super) fn previews() -> Vec<Attachment> {
    let all = GIFS.iter().enumerate();
    all.map(|(ix, gif)| gif.preview(ix)).collect()
}

impl EmojiPanel {
    /// Also offers moving pictures, where a file can be sent.
    pub fn with_gifs(mut self) -> Self {
        self.previews = previews();
        self
    }

    pub(super) fn chosen_gif(&self) -> Option<&'static Gif> {
        GIFS.get(*self.gifs.get(self.chosen)?)
    }

    pub(super) fn pick_gif(&self, cx: &mut Context<Self>) {
        if let Some(gif) = self.chosen_gif() {
            cx.emit(EmojiEvent::Gif(NewFile::from_bytes(gif.file, gif.bytes)));
        }
    }

    pub(super) fn render_tabs(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let options = [
            (
                "panel-emoji",
                "emoji.title",
                AppIcon::FaceSlightlySmiling,
                Tab::Emoji,
            ),
            ("panel-gif", "gif.title", AppIcon::Film, Tab::Gif),
        ];
        let options = options.map(|(id, label, icon, tab)| {
            let show = cx.listener(move |this: &mut Self, _, window: &mut Window, cx| {
                this.show_tab(tab, window, cx);
            });
            let option = switch_option(id, text(label), icon, self.tab == tab, true, cx, show);
            div().flex_1().child(option)
        });
        (!self.previews.is_empty()).then(|| {
            h_flex()
                .id("panel-tabs")
                .role(Role::TabList)
                .p(rems(0.1875))
                .gap(rems(0.1875))
                .rounded(rems(0.8125))
                .bg(cx.theme().tab_bar_segmented)
                .children(options)
        })
    }

    pub(super) fn render_gifs(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let count = self.gifs.len();
        let gifs = self.gifs.clone();
        let mut cells: Vec<AnyElement> = Vec::with_capacity(count);
        for (at, ix) in gifs.into_iter().enumerate() {
            cells.push(self.render_gif(at, ix, count, window, cx));
        }
        let rows = cells.into_iter().fold(Vec::new(), |mut rows, cell| {
            match rows.last_mut() {
                Some(row) if Vec::len(row) < COLUMNS => row.push(cell),
                _ => rows.push(vec![cell]),
            }
            rows
        });
        let rows = rows.into_iter().map(|row| {
            let empty = COLUMNS - row.len();
            h_flex()
                .flex_none()
                .gap(rems(GAP))
                .children(row)
                .children((0..empty).map(|_| div().flex_1()))
        });
        div()
            .relative()
            .h(rems(CELL * SHOWN))
            .child(
                v_flex()
                    .id("gif-grid")
                    .role(Role::ListBox)
                    .aria_label(text("gif.title"))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.gif_scroll)
                    .gap(rems(GAP))
                    .children(rows),
            )
            .vertical_scrollbar(&self.gif_scroll)
    }

    fn render_gif(
        &self,
        at: usize,
        ix: usize,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_chosen = at == self.chosen;
        let shown = self.previews.get(ix).map(|file| picture(file, window, cx));
        let still = !is_chosen || cx.reduce_motion();
        let theme = cx.theme();
        let image = match shown {
            // Only the chosen one moves. Ten at once would be a fair.
            Some(Shown::Ready(image)) => {
                let view = PictureView::new(format!("gif-{ix}"), image)
                    .corner(px(9.))
                    .cut();
                Some(if still { view.still() } else { view })
            }
            _ => None,
        };
        div()
            .id(("gif", ix))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(GIFS[ix].name())
            .aria_selected(is_chosen)
            .aria_position_in_set(at + 1)
            .aria_size_of_set(count)
            .flex_1()
            .min_w_0()
            .h(rems(5.))
            .p(px(2.))
            .rounded(px(13.))
            .border_2()
            .border_color(theme.transparent)
            .when(is_chosen, |cell| cell.border_color(theme.ring))
            .cursor_pointer()
            .child(
                div()
                    .size_full()
                    .rounded(px(9.))
                    .bg(theme.muted)
                    .children(image),
            )
            .on_mouse_move(cx.listener(move |this, _, _, cx| this.choose(at, cx)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.choose(at, cx);
                this.pick(cx);
            }))
            .into_any_element()
    }

    pub(super) fn render_gif_foot(&self, cx: &App) -> impl IntoElement + use<> {
        let line = h_flex()
            .flex_none()
            .h(rems(3.))
            .px_1()
            .pt_2()
            .border_t_1()
            .border_color(cx.theme().border);
        match self.chosen_gif() {
            Some(gif) => line.type_row().child(gif.name()),
            None => line
                .type_meta()
                .text_color(cx.theme().muted_foreground)
                .child(text("gif.nothing")),
        }
    }

    pub(super) fn gif_label(&self) -> SharedString {
        self.chosen_gif().map_or_else(
            || text("gif.nothing"),
            |gif| text_with("emoji.chosen", "name", &gif.name()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_find_moving_pictures() {
        assert_eq!(found("").len(), GIFS.len());
        for (ix, gif) in GIFS.iter().enumerate() {
            assert!(found(&gif.name()).contains(&ix));
            // By what it is for, not only by its name.
            let words = text(&format!("gif.{}_words", gif.key));
            for word in words.split(", ") {
                assert!(found(word).contains(&ix), "{word}");
            }
        }
        assert_eq!(found("xyz"), [0; 0]);
    }

    #[test]
    fn every_one_is_a_small_picture_that_moves() {
        for gif in &GIFS {
            assert!(gif.bytes.starts_with(b"GIF89a"), "{}", gif.file);
            assert!(gif.bytes.len() < 64 * 1024, "{}", gif.file);
        }
    }
}
