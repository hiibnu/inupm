use std::rc::Rc;

use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{DocId, SharedDoc, Workspace};
use inupm_ui::{
    IconTile, TypeScale, app_tokens, doc_changed_label, doc_home_label, doc_title, text,
};

use crate::task_slip::frame;

type OpenHandler = Rc<dyn Fn(DocId, &mut Window, &mut App)>;

/// A document as a small raised card. One that is gone still says its name, but
/// not one that the reader never saw.
#[derive(IntoElement)]
pub struct DocSlip {
    id: DocId,
    title: SharedString,
    detail: Option<SharedString>,
    can_open: bool,
    is_target: bool,
    on_open: Option<OpenHandler>,
}

impl DocSlip {
    pub fn new(shared: &SharedDoc, data: &Workspace) -> Self {
        let doc = data.doc(shared.id);
        let title = doc.map_or(&shared.title, |doc| doc.title());
        let title = if shared.is_unseen() {
            text("doc.unseen")
        } else {
            doc_title(title)
        };
        let detail = doc.map_or_else(
            || (!shared.is_unseen()).then(|| text("doc.gone")),
            |doc| {
                let home = doc_home_label(doc.home, data);
                Some(format!("{home} · {}", doc_changed_label(doc, data)).into())
            },
        );
        Self {
            id: shared.id,
            title,
            detail,
            can_open: doc.is_some(),
            is_target: false,
            on_open: None,
        }
    }

    /// Whether a search led to this card.
    pub(crate) fn target(mut self, is_target: bool) -> Self {
        self.is_target = is_target;
        self
    }

    /// Makes the card lead to the document.
    pub fn on_open(mut self, open: impl Fn(DocId, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(open));
        self
    }
}

impl RenderOnce for DocSlip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let (hover, ring, muted) = (theme.list_hover, theme.ring, theme.muted_foreground);
        let tint = app_tokens(cx).pastel(if self.can_open { 3 } else { 0 });
        let label = format!(
            "{}, {}",
            self.title,
            self.detail.clone().unwrap_or_default()
        );
        let id = self.id;
        let card = frame(self.is_target, cx)
            .child(IconTile::new(Icon::new(AppIcon::NotebookText), tint, 2.75))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .type_row()
                            .font_weight(FontWeight::MEDIUM)
                            .line_clamp(2)
                            .text_ellipsis()
                            .when(!self.can_open, |title| title.text_color(muted))
                            .child(self.title),
                    )
                    .children(self.detail.map(|detail| {
                        div()
                            .pt(rems(0.1875))
                            .type_meta()
                            .tabular()
                            .truncate()
                            .text_color(muted)
                            .child(detail)
                    })),
            );
        match self.on_open.filter(|_| self.can_open) {
            None => card.into_any_element(),
            Some(on_open) => card
                .id(("doc-slip", id.0))
                .test_support()
                .role(Role::Button)
                .aria_label(label)
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .hover(|style| style.bg(hover))
                .focus_visible(|style| style.border_color(ring))
                .on_click(move |_, window, cx| on_open(id, window, cx))
                .into_any_element(),
        }
    }
}
