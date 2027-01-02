//! What the page shows, and in which order.

use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Point, Role, SharedString,
    StatefulInteractiveElement, Styled,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::DropdownMenu,
    },
    rems,
};
use inupm_ui::{Choices, choose, switch_option, text};

use super::SalesView;

/// What the page shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Deals,
    Contacts,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Newest,
    /// Open deals by the day by which they should be won, then all others.
    Due,
}

impl Order {
    fn label(self) -> SharedString {
        text(match self {
            Self::Newest => "sales.by_newest",
            Self::Due => "sales.by_due",
        })
    }
}

impl SalesView {
    pub(super) fn render_parts(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let parts = [
            (
                "sales-deals",
                "sales.part",
                AppIcon::TrendingUp,
                Part::Deals,
            ),
            (
                "sales-contacts",
                "sales.contacts",
                AppIcon::UserRound,
                Part::Contacts,
            ),
        ];
        let options = parts.map(|(id, label, icon, part)| {
            switch_option(
                id,
                text(label),
                icon,
                self.part == part,
                true,
                cx,
                cx.listener(move |this, _, _, cx| {
                    this.part = part;
                    this.scroll.set_offset(Point::default());
                    cx.notify();
                }),
            )
        });
        h_flex().flex_none().px_6().pb_3().child(
            h_flex()
                .id("sales-parts")
                .role(Role::TabList)
                .aria_label(text("sales.title"))
                .p(rems(0.1875))
                .gap(rems(0.1875))
                .rounded(rems(0.8125))
                .bg(cx.theme().tab_bar_segmented)
                .children(options),
        )
    }

    pub(super) fn render_order(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (current, view) = (self.order, cx.weak_entity());
        let label = current.label();
        Button::new("sales-order")
            .ghost()
            .large()
            .icon(AppIcon::ArrowUpDown)
            .accessibility_label(format!("{}: {label}", text("sales.order")))
            .label(label)
            .dropdown_menu(move |menu, _, _| {
                let choices: Choices<Order> = [Order::Newest, Order::Due]
                    .map(|it| (it, it.label()))
                    .into();
                let view = view.clone();
                choose(menu, &choices, current, move |order, _, cx| {
                    // An error means that the page closed.
                    _ = view.update(cx, |this, cx| {
                        this.order = order;
                        cx.notify();
                    });
                })
            })
    }
}
