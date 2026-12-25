use gpui_kit::{
    App, IntoElement, ParentElement, RenderOnce, Styled, Window,
    component::{Icon, Sizable},
    div, rems,
};

use crate::Tint;

/// A soft coloured square with an icon, for channels, projects, and tasks.
#[derive(IntoElement)]
pub struct IconTile {
    icon: Icon,
    tint: Tint,
    size: f32,
}

impl IconTile {
    /// `size` is in rem.
    pub fn new(icon: impl Into<Icon>, tint: Tint, size: f32) -> Self {
        Self {
            icon: icon.into(),
            tint,
            size,
        }
    }
}

impl RenderOnce for IconTile {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(rems(self.size))
            .rounded(rems(self.size * 0.3))
            .bg(self.tint.fill)
            .text_color(self.tint.ink)
            .child(
                self.icon
                    .with_size(rems(self.size * 0.5).to_pixels(gpui_kit::px(16.))),
            )
    }
}
