//! The rows of messages that wait for their time.

use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Point,
    Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    relative, rems,
};
use inupm_domain::{ScheduledId, markup::one_line};
use inupm_ui::{StartRing, TypeScale, plan_title, text};

use super::{DraftsEvent, DraftsView, Entry, TILE, describe, leading, tile};
use crate::{row::row_action, view::ROW};

impl DraftsView {
    /// Where a calendar opens for someone who uses the keyboard.
    pub(super) fn below_selected(&self) -> Point<Pixels> {
        let bounds = self
            .selected_row()
            .and_then(|ix| self.scroll.bounds_for_item(self.child_of(ix)));
        let bounds = bounds.unwrap_or_else(|| self.scroll.bounds());
        bounds.bottom_left() + self.scroll.offset()
    }

    pub(super) fn render_waiting(&self, id: ScheduledId, cx: &Context<Self>) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let waiting = data.scheduled(id)?;
        let place = waiting.place.draft_place();
        // Its words stay when the place is gone.
        let (name, detail) =
            describe(place, data).unwrap_or_else(|| (text("later.no_place"), None));
        let is_stuck = data.is_stuck(waiting);
        let time = if is_stuck {
            text("later.stuck")
        } else {
            plan_title(waiting.at, data.now())
        };
        let preview = SharedString::from(one_line(&waiting.words()));
        let entry = Entry::Waiting(id);
        let is_selected = self.selected == Some(entry);
        let is_start = self.selected.is_none() && self.rows.first() == Some(&entry);
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let group = SharedString::from(format!("waiting-row-{}", id.0));
        let label = [Some(name.clone()), detail.clone(), Some(preview.clone())];
        let label = label.into_iter().flatten().chain([time.clone()]);
        let label = label.collect::<Vec<_>>().join(", ");
        let first = h_flex()
            .gap(rems(0.375))
            .type_row()
            .child(
                div()
                    .flex_none()
                    .max_w(relative(if detail.is_some() { 0.6 } else { 1. }))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .children(
                detail.map(|detail| div().min_w_0().truncate().text_color(muted).child(detail)),
            );
        let when = h_flex()
            .flex_none()
            .gap_1p5()
            .type_meta()
            .tabular()
            .text_color(if is_stuck { theme.danger } else { muted })
            .child(Icon::new(AppIcon::Clock).xsmall())
            .child(time);
        Some(
            h_flex()
                .id(("waiting", id.0))
                .test_support()
                .group(group.clone())
                .role(Role::ListBoxOption)
                .aria_label(label)
                .aria_selected(is_selected)
                .flex_none()
                .w_full()
                .relative()
                .h(rems(ROW))
                .px_3()
                .gap_3()
                .rounded(rems(0.75))
                .cursor_pointer()
                .map(|row| {
                    if is_selected {
                        row.bg(theme.list_active).aria_active_descendant()
                    } else {
                        row.hover(|style| style.bg(hover))
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| this.open(entry, cx)))
                .child(
                    leading(place, data, cx).unwrap_or_else(|| tile(TILE, cx).into_any_element()),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(first)
                        .child(div().type_row().truncate().child(preview)),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .when(!is_selected, |actions| {
                            actions.invisible().group_hover(group, Styled::visible)
                        })
                        .children(Self::waiting_actions(id, cx)),
                )
                .child(when)
                .children(is_start.then(|| StartRing::new(&self.focus, rems(0.75))))
                .child(self.marks.note(entry.number(), &self.scroll))
                .into_any_element(),
        )
    }

    fn waiting_actions(id: ScheduledId, cx: &Context<Self>) -> Vec<AnyElement> {
        let entry = Entry::Waiting(id);
        vec![
            row_action(
                ("send-now", id.0),
                Icon::new(AppIcon::Send),
                "later.send_now",
                "⌘↵",
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.focus.focus(window, cx);
                cx.emit(DraftsEvent::SendNow(id));
            }))
            .into_any_element(),
            row_action(
                ("move-waiting", id.0),
                Icon::new(AppIcon::Clock),
                "later.move",
                "D",
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.focus.focus(window, cx);
                this.selected = Some(entry);
                cx.emit(DraftsEvent::Move(id, window.mouse_position()));
                cx.notify();
            }))
            .into_any_element(),
            row_action(
                ("cancel-waiting", id.0),
                Icon::new(AppIcon::Trash),
                "later.cancel",
                "⌫",
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.focus.focus(window, cx);
                this.discard(entry, window, cx);
            }))
            .into_any_element(),
        ]
    }
}
