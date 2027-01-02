//! Pictures large, one after the other.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, Role, SharedString, StatefulInteractiveElement,
    Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogEntrance,
        h_flex,
        live_region::LiveRegion,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{Attachment, FileId, FilePlace, FileSource, Workspace};
use inupm_ui::{
    TypeScale,
    files::{copy_picture, large_picture, open_file, picture_body, reveal_file, size_label},
    text, text_with, text_with_all, when_label,
};

use crate::{
    CopyPicture, NextPicture, OpenPicture, PreviousPicture, RevealPicture, VIEWER_CONTEXT,
    VisitPicture,
};

/// Left free around the viewer.
const MARGIN: Pixels = px(40.);
const WIDEST: Pixels = px(1200.);
/// Room for a button beside the picture.
const SIDE: f32 = 4.;

type Visit = Rc<dyn Fn(FilePlace, &mut Window, &mut App)>;

/// Lives as long as it is open.
pub struct Viewer {
    workspace: Entity<Workspace>,
    pictures: Vec<(FilePlace, FileId)>,
    at: usize,
    on_visit: Visit,
    focus: FocusHandle,
    _subscription: Subscription,
}

fn button(id: &'static str, icon: Icon, label: &str) -> Button {
    Button::new(id)
        .ghost()
        .icon(icon)
        .accessibility_label(text(label))
        .tooltip(text(label))
}

impl Focusable for Viewer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Shows a picture above everything else. The arrow keys go through the others.
/// `on_visit` goes to where a picture was sent.
pub fn open_viewer(
    workspace: &Entity<Workspace>,
    pictures: Vec<(FilePlace, FileId)>,
    first: FileId,
    on_visit: impl Fn(FilePlace, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Option<Entity<Viewer>> {
    let at = pictures.iter().position(|(_, id)| *id == first)?;
    let viewer = cx.new(|cx| Viewer {
        workspace: workspace.clone(),
        pictures,
        at,
        on_visit: Rc::new(on_visit),
        focus: cx.focus_handle(),
        _subscription: cx.observe_in(workspace, window, Viewer::follow),
    });
    let (shown, is_new) = (viewer.clone(), Cell::new(true));
    window.open_dialog(cx, move |dialog, window, cx| {
        let area = window.viewport_size();
        if is_new.replace(false) {
            shown.focus_handle(cx).focus(window, cx);
        }
        dialog
            .w((area.width - MARGIN * 2.).min(WIDEST))
            .p_0()
            .margin_top(MARGIN)
            .close_button(false)
            .entrance(DialogEntrance::None)
            .child(div().h(area.height - MARGIN * 2.).child(shown.clone()))
    });
    Some(viewer)
}

impl Viewer {
    /// The picture on screen.
    pub fn shown(&self) -> Option<(FilePlace, FileId)> {
        self.pictures.get(self.at).copied()
    }

    /// Lets go of pictures that are gone, and closes after the last one.
    fn follow(&mut self, _: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let before = self.pictures.len();
        let gone_before = self.pictures.iter().take(self.at);
        let gone_before = gone_before.filter(|(place, id)| data.file_at(*place, *id).is_none());
        let shift = gone_before.count();
        self.pictures
            .retain(|(place, id)| data.file_at(*place, *id).is_some());
        if self.pictures.is_empty() {
            if before > 0 {
                window.close_dialog(cx);
            }
            return;
        }
        self.at = (self.at - shift).min(self.pictures.len() - 1);
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let last = self.pictures.len().saturating_sub(1);
        self.at = if forward {
            (self.at + 1).min(last)
        } else {
            self.at.saturating_sub(1)
        };
        cx.notify();
    }

    fn with_file(
        &self,
        run: fn(&Attachment, &mut Window, &mut App),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.shown();
        let file = shown.and_then(|(place, id)| self.workspace.read(cx).file_at(place, id));
        if let Some(file) = file.cloned() {
            run(&file, window, cx);
        }
    }

    fn visit(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((place, _)) = self.shown().filter(|(place, _)| can_visit(*place)) {
            let visit = self.on_visit.clone();
            window.close_dialog(cx);
            window.defer(cx, move |window, cx| visit(place, window, cx));
        }
    }

    // Drawing

    fn render_header(&self, file: &Attachment, place: FilePlace, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let mut detail = Vec::new();
        if self.pictures.len() > 1 {
            let (at, count) = (self.at + 1, self.pictures.len());
            let values = [("at", &*at.to_string()), ("count", &*count.to_string())];
            detail.push(text_with_all("files.position", &values));
        }
        detail.push(size_label(file.size));
        if let Some(found) = data.found_file(place, file.id) {
            let by = data.member(found.by);
            detail.push(
                by.map_or("", |member| member.first_name())
                    .to_owned()
                    .into(),
            );
            detail.push(when_label(found.at, data.now()));
        }
        let detail = detail.join(" · ");
        let spoken = format!("{}, {detail}", file.name);
        let go = match place {
            FilePlace::Message(_) => "files.go",
            FilePlace::Approval(_) => "files.go_approval",
            _ => "files.go_task",
        };
        h_flex()
            .flex_none()
            .h(rems(4.))
            .pl_6()
            .pr_4()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .type_heading()
                            .truncate()
                            .child(SharedString::from(&file.name)),
                    )
                    .child(
                        div()
                            .type_meta()
                            .tabular()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(detail),
                    )
                    .child(
                        LiveRegion::new("viewer-status", spoken)
                            .absolute()
                            .size_0()
                            .overflow_hidden(),
                    ),
            )
            .when(can_visit(place), |header| {
                header.child(
                    button("viewer-go", Icon::new(AppIcon::MessageSquare), go)
                        .on_click(cx.listener(|this, _, window, cx| this.visit(window, cx))),
                )
            })
            .child(
                button("viewer-copy", Icon::new(IconName::Copy), "files.copy").on_click(
                    cx.listener(|this, _, window, cx| this.with_file(copy_picture, window, cx)),
                ),
            )
            .children(Self::ways_out(file, cx))
            .child(
                button("viewer-close", Icon::new(IconName::Close), "files.close")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .into_any_element()
    }

    /// What can be done with the file outside of the application.
    fn ways_out(file: &Attachment, cx: &Context<Self>) -> Vec<Button> {
        if matches!(file.source, FileSource::Server { .. }) {
            let icon = Icon::new(AppIcon::Download);
            let download = button("viewer-download", icon, "files.download");
            return vec![download.on_click(cx.listener(|this, _, window, cx| {
                this.with_file(open_file, window, cx);
            }))];
        }
        let icon = Icon::new(IconName::FolderOpen);
        let reveal = button("viewer-reveal", icon, "files.reveal");
        let icon = Icon::new(IconName::ExternalLink);
        let open = button("viewer-open", icon, "files.open");
        vec![
            reveal.on_click(cx.listener(|this, _, window, cx| {
                this.with_file(reveal_file, window, cx);
            })),
            open.on_click(cx.listener(|this, _, window, cx| {
                this.with_file(open_file, window, cx);
            })),
        ]
    }

    /// A button beside the picture. It stays in its place at the end, but has
    /// nothing to do there.
    fn render_step(&self, forward: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (id, icon, label) = if forward {
            ("viewer-next", IconName::ChevronRight, "files.next")
        } else {
            ("viewer-previous", IconName::ChevronLeft, "files.previous")
        };
        let has_more = if forward {
            self.at + 1 < self.pictures.len()
        } else {
            self.at > 0
        };
        div()
            .flex_none()
            .w(rems(SIDE))
            .flex()
            .justify_center()
            .when(has_more, |side| {
                side.child(
                    Button::new(id)
                        .ghost()
                        .size(rems(2.75))
                        .icon(icon)
                        .accessibility_label(text(label))
                        .tooltip(text(label))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.step(forward, cx);
                            // The button may be gone at the end.
                            this.focus.focus(window, cx);
                        })),
                )
            })
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.shown();
        let file = shown.and_then(|(place, id)| self.workspace.read(cx).file_at(place, id));
        let name = file.map_or_default(|file| SharedString::from(&file.name));
        let page = v_flex()
            .id("file-viewer")
            .test_support()
            .key_context(VIEWER_CONTEXT)
            .track_focus(&self.focus)
            .role(Role::Group)
            .aria_label(text_with("files.viewer", "name", &name))
            .size_full()
            .on_action(cx.listener(|this, _: &NextPicture, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousPicture, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &CopyPicture, window, cx| {
                this.with_file(copy_picture, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenPicture, window, cx| {
                this.with_file(open_file, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RevealPicture, window, cx| {
                this.with_file(reveal_file, window, cx);
            }))
            .on_action(cx.listener(|this, _: &VisitPicture, window, cx| this.visit(window, cx)));
        let (Some(file), Some((place, _))) = (file.cloned(), shown) else {
            return page;
        };
        let state = large_picture(&file, window, cx);
        let corner = rems(0.5).to_pixels(window.rem_size());
        let body = picture_body(&file, &state, corner, false, cx);
        let has_others = self.pictures.len() > 1;
        page.child(self.render_header(&file, place, cx)).child(
            h_flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .pb_6()
                .when(!has_others, Styled::px_6)
                .when(has_others, |area| area.child(self.render_step(false, cx)))
                .child(div().flex_1().min_w_0().h_full().child(body))
                .when(has_others, |area| area.child(self.render_step(true, cx))),
        )
    }
}

fn can_visit(place: FilePlace) -> bool {
    !matches!(place, FilePlace::Draft(_))
}
