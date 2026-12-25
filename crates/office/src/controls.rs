//! What floats above the map: the bar with commands and the minimap.

use gpui_kit::{
    Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName as AppIcon,
    canvas,
    component::{
        ActiveTheme, IconName, Selectable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_ui::{AvatarStack, Elevation, PersonToken, TokenSize, TypeScale, text, text_with};

use crate::{
    GoToDesk, KnockNearby, OfficeView, ToggleMinimap, WaveNearby, ZoomIn, ZoomOut, minimap,
    paint::Scene,
    view::{Space, ZOOM_STEP},
};

const CONTEXT: Option<&str> = Some("Office");

impl OfficeView {
    pub(crate) fn render_controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const FACES: usize = 4;
        let camera = self.render_camera_buttons(cx);
        let theme = cx.theme();
        let workspace = self.workspace.read(cx);
        let nearby: Vec<_> = self
            .world
            .hearing()
            .filter_map(|id| workspace.member(id))
            .collect();
        let faces: Vec<_> = nearby
            .iter()
            .take(FACES)
            .map(|member| PersonToken::new(member).size(TokenSize::Medium))
            .collect();
        let more = nearby.len() - faces.len();
        let has_company = !faces.is_empty();
        let door = self
            .world
            .shut_door_nearby()
            .filter(|room| self.world.knocking() != Some(room.id))
            .map(|room| (room.id, text_with("office.knock_room", "room", &room.name)));
        let has_words = self.space == Space::Full;
        let separator = || div().flex_none().w_px().h_6().bg(theme.border);
        let status = div()
            .id("office-status")
            .test_support()
            .role(Role::Status)
            .aria_label(self.status(cx))
            .min_w_0()
            .px_2()
            .type_row()
            .map(|status| {
                if has_words {
                    status.truncate()
                } else {
                    status.text_center().line_clamp(2).text_ellipsis()
                }
            })
            .child(self.status(cx));
        let (above, beside) = if has_words {
            (None, Some(status))
        } else {
            (Some(status), None)
        };
        let commands = h_flex()
            .max_w_full()
            .gap_2()
            .children((has_company && has_words).then(|| {
                div()
                    .flex_none()
                    .pl_1()
                    .child(AvatarStack::new(faces, more, theme.popover))
            }))
            .children(beside)
            .children(has_company.then(|| {
                named(Button::new("wave-nearby"), text("office.wave"), has_words)
                    .ghost()
                    .flex_none()
                    .icon(AppIcon::Hand)
                    .tooltip_with_action(text("office.wave_nearby"), &WaveNearby, CONTEXT)
                    .on_click(cx.listener(|this, _, window, cx| this.wave_nearby(window, cx)))
            }))
            .children(door.map(|(room, label)| {
                named(Button::new("knock-nearby"), label.clone(), has_words)
                    .ghost()
                    .flex_none()
                    .icon(AppIcon::DoorClosed)
                    .tooltip_with_action(label, &KnockNearby, CONTEXT)
                    .on_click(cx.listener(move |this, _, window, cx| this.knock(room, window, cx)))
            }))
            .child(separator())
            .child(
                named(Button::new("my-desk"), text("office.my_desk"), has_words)
                    .ghost()
                    .flex_none()
                    .icon(AppIcon::House)
                    .tooltip_with_action(text("office.my_desk"), &GoToDesk, CONTEXT)
                    .on_click(cx.listener(|this, _, window, cx| this.go_to_desk(window, cx))),
            )
            .child(separator())
            .child(camera);
        v_flex()
            .id("office-controls")
            .occlude()
            .items_center()
            .max_w_full()
            .p_2()
            .gap_2()
            .rounded(rems(1.125))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .floating(cx)
            .children(above)
            .child(commands)
    }

    fn render_camera_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .flex_none()
            .gap_2()
            .child(
                Button::new("toggle-minimap")
                    .ghost()
                    .flex_none()
                    .selected(self.is_minimap_shown)
                    .icon(AppIcon::Map)
                    .accessibility_label(text("office.minimap"))
                    .tooltip_with_action(text("office.toggle_minimap"), &ToggleMinimap, CONTEXT)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_minimap(cx))),
            )
            .child(
                Button::new("zoom-out")
                    .ghost()
                    .flex_none()
                    .icon(IconName::Minus)
                    .accessibility_label(text("office.zoom_out"))
                    .tooltip_with_action(text("office.zoom_out"), &ZoomOut, CONTEXT)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1. / ZOOM_STEP, cx))),
            )
            .child(
                Button::new("zoom-in")
                    .ghost()
                    .flex_none()
                    .icon(IconName::Plus)
                    .accessibility_label(text("office.zoom_in"))
                    .tooltip_with_action(text("office.zoom_in"), &ZoomIn, CONTEXT)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, cx))),
            )
    }

    pub(crate) fn render_minimap(
        &self,
        scene: std::rc::Rc<Scene>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let height = minimap::height(self.world.floor());
        let (map, bounds) = (self.bounds.clone(), self.minimap.clone());
        div()
            .id("office-minimap")
            .test_support()
            .role(Role::Image)
            .aria_label(text("office.minimap"))
            .occlude()
            .cursor_pointer()
            .p(px(6.))
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .floating(cx)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    // The map keeps the keyboard, so walking goes on.
                    window.prevent_default();
                    this.look_at(event.position, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) && !this.is_dragging() {
                    this.look_at(event.position, cx);
                }
            }))
            .child(
                canvas(
                    move |view, _, _| bounds.set(view),
                    move |view, (), window, _| {
                        minimap::paint(&scene, map.get().size, view, window);
                    },
                )
                .w(px(minimap::WIDTH))
                .h(px(height)),
            )
    }
}

/// Writes the name of a command on its button, or leaves only the icon.
pub(crate) fn named(button: Button, name: SharedString, has_words: bool) -> Button {
    if has_words {
        button.label(name)
    } else {
        button.accessibility_label(name)
    }
}
