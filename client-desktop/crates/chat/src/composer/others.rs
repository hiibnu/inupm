//! Words that somebody wrote in the same place on another device at the same
//! time. Nothing takes them away by itself.

use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        live_region::LiveRegion,
        v_flex,
    },
    div, rems,
};
use inupm_domain::{Workspace, markup::one_line};
use inupm_ui::{TypeScale, copy_words, text, text_count};

use super::Composer;

impl Composer {
    pub(super) fn follow_others(&mut self, cx: &mut Context<Self>) {
        let Some(kept) = &mut self.kept else {
            return;
        };
        let others = self.workspace.read(cx).other_words(kept.place);
        let others: Vec<_> = others.map(|it| it.version).collect();
        if others != kept.others {
            kept.others = others;
            cx.notify();
        }
    }

    pub(super) fn render_others(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let place = self.kept.as_ref()?.place;
        let mut others = self.workspace.read(cx).other_words(place);
        let first = others.next()?.clone();
        let count = 1 + others.count() as u64;
        let title = text_count("drafts.one_other", "drafts.others", count);
        let preview = SharedString::from(one_line(&first.text));
        let theme = cx.theme();
        let (version, words) = (first.version, first.text);
        let icon = Icon::new(AppIcon::Info)
            .small()
            .text_color(theme.muted_foreground);
        let words_of = v_flex()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .type_row()
                    .child(LiveRegion::new("other-words-title", title.clone())),
            )
            .child(
                div()
                    .type_meta()
                    .line_clamp(3)
                    .text_ellipsis()
                    .text_color(theme.muted_foreground)
                    .child(preview),
            );
        let button =
            |id: &'static str, label: &str| Button::new(id).ghost().small().label(text(label));
        let buttons = h_flex()
            .flex_none()
            .gap_1()
            .child(
                button("insert-other", "drafts.insert").on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.keep(cx);
                        this.change_others(cx, |data| data.insert_other_words(place, version));
                        this.focus(window, cx);
                    },
                )),
            )
            .child(
                button("copy-other", "drafts.copy")
                    .on_click(move |_, _, cx| copy_words(words.to_string(), cx)),
            )
            .child(
                button("remove-other", "drafts.remove").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.change_others(cx, |data| {
                            data.drop_other_words(place, version).is_some()
                        });
                    },
                )),
            );
        Some(
            h_flex()
                .id("other-words")
                .test_support()
                .aria_label(title)
                .mx_1()
                .mt_1()
                .px_3()
                .py_2()
                .gap_2p5()
                .flex_wrap()
                .rounded(rems(0.75))
                .bg(theme.muted)
                .child(icon)
                .child(words_of)
                .child(buttons),
        )
    }

    fn change_others(&self, cx: &mut Context<Self>, change: impl FnOnce(&mut Workspace) -> bool) {
        self.workspace.update(cx, |data, cx| {
            if change(data) {
                cx.notify();
            }
        });
    }
}
