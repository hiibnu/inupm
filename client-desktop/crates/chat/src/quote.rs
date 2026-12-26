use std::rc::Rc;

use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{ActiveTheme, h_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Quote, Workspace};
use inupm_ui::{
    Actor, ActorToken, TokenSize, TypeScale, date_label, files::FileGroup, moment_label, text,
    text_with,
};

use crate::{MessageText, message_row::Found};

type OpenHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// A message that was passed on, with who wrote it, where, and when.
#[derive(IntoElement)]
pub struct QuoteCard {
    author: Option<ActorToken>,
    name: SharedString,
    origin: SharedString,
    body: MessageText,
    /// Whether it says anything besides its files.
    has_words: bool,
    files: Option<FileGroup>,
    found: Found,
    on_open: Option<(SharedString, OpenHandler)>,
}

impl QuoteCard {
    pub fn new(quote: &Quote, workspace: &Workspace) -> Self {
        let author = Actor::of(quote.author, workspace);
        let day = quote.at.day() != workspace.now().day();
        let day = day.then(|| date_label(quote.at, workspace.now()));
        let chat = quote
            .source()
            .and_then(|source| workspace.conversation(source.chat));
        // Nobody outside a private channel may learn that it is there.
        let place = chat.filter(|chat| workspace.can_see(chat)).map(|chat| {
            match workspace.other_person(chat) {
                Some(_) => text("nav.direct"),
                None => chat.title().into(),
            }
        });
        let origin = [place, day, Some(moment_label(quote.at))];
        let origin: Vec<_> = origin.into_iter().flatten().collect();
        Self {
            author: author.as_ref().map(|author| author.token(TokenSize::Small)),
            name: author.map_or_default(|author| author.name()),
            origin: origin.join(" · ").into(),
            body: MessageText::new(&quote.body, workspace),
            has_words: !quote.body.is_empty(),
            files: None,
            found: Found::default(),
            on_open: None,
        }
    }

    /// The files that came with it.
    pub fn files(mut self, files: FileGroup) -> Self {
        self.files = Some(files);
        self
    }

    pub(crate) fn found(mut self, found: Found) -> Self {
        self.found = found;
        self
    }

    /// Makes the card lead to the original.
    pub fn on_open(
        mut self,
        id: impl Into<SharedString>,
        open: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open = Some((id.into(), Rc::new(open)));
        self
    }
}

impl RenderOnce for QuoteCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let (hover, ring) = (theme.list_hover, theme.ring);
        let label = text_with("forward.open", "name", &self.name);
        let card = div()
            .max_w_full()
            .px_4()
            .py_3()
            .rounded(rems(1.))
            .border_1()
            .border_color(if self.found.is_target {
                ring
            } else {
                theme.border
            })
            .bg(theme.popover)
            .child(
                h_flex()
                    .pb_1p5()
                    .gap_2()
                    .type_meta()
                    .children(self.author)
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.name),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .tabular()
                            .text_color(theme.muted_foreground)
                            .child(self.origin),
                    ),
            )
            .when(self.has_words, |card| {
                card.child(self.body.on_card().find(self.found.words))
            })
            .children(self.files.map(|files| {
                // A click on a file must not lead to the original as well.
                div()
                    .occlude()
                    .when(self.has_words, Styled::pt_2)
                    .child(files)
            }));
        match self.on_open {
            None => card.into_any_element(),
            Some((id, open)) => card
                .id(id)
                .test_support()
                .role(Role::Button)
                .aria_label(label)
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .hover(|style| style.bg(hover))
                .focus_visible(|style| style.border_color(ring))
                .on_click(move |_, window, cx| open(window, cx))
                .into_any_element(),
        }
    }
}
