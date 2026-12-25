use gpui_kit::{
    App, AppContext, ClickEvent, Context, ElementId, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Rems, RenderOnce, SharedString,
    Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, FocusTrapElement, IconName, Selectable, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        popover::{Popover, PopoverState},
    },
    deferred, div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{CommentId, Emoji, MessagePath, Reaction, ReactionKind, TaskId, Workspace};
use inupm_ui::{Elevation, ReactionGlyph, TypeScale, app_tokens, reaction_label, text, text_with};

use crate::emoji::{EmojiEvent, EmojiPanel};

/// Side of a button in the toolbar of a message.
pub const TOOL: Rems = rems(1.75);

/// Something that people react to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reactable {
    Message(MessagePath),
    Comment(TaskId, CommentId),
}

impl Reactable {
    fn can_react(self, data: &Workspace) -> bool {
        match self {
            Self::Message(path) => data.can_write(path.chat),
            Self::Comment(task, _) => data.task(task).is_some() && data.can_change_task(task),
        }
    }

    fn toggle(self, workspace: &Entity<Workspace>, kind: &ReactionKind, cx: &mut App) {
        let kind = kind.clone();
        workspace.update(cx, |workspace, cx| {
            let is_changed = match self {
                Self::Message(path) => workspace.toggle_reaction(path, &kind),
                Self::Comment(task, id) => workspace.toggle_comment_reaction(task, id, kind),
            };
            if is_changed {
                cx.notify();
            }
        });
    }

    /// A message and a comment can share a number.
    fn id(self, name: &'static str) -> ElementId {
        match self {
            Self::Message(path) => (name, path.id.0).into(),
            Self::Comment(_, id) => SharedString::from(format!("{name}-comment-{}", id.0)).into(),
        }
    }

    fn chip_id(self, kind: &ReactionKind) -> SharedString {
        let kind = match kind {
            ReactionKind::Emoji(Emoji::Plain(glyph)) => glyph.to_string(),
            ReactionKind::Emoji(Emoji::Custom(id)) => format!("custom-{}", id.0),
            drawn => format!("{drawn:?}"),
        };
        match self {
            Self::Message(path) => format!("reaction-{}-{kind}", path.id.0),
            Self::Comment(_, id) => format!("comment-reaction-{}-{kind}", id.0),
        }
        .into()
    }
}

/// Everyone who reacted, starting with the current member.
fn names(reaction: &Reaction, data: &Workspace) -> String {
    let me = data.me();
    let others = reaction.by.iter().filter(|member| **member != me);
    let others = others.filter_map(|member| data.member(*member));
    reaction
        .by
        .contains(&me)
        .then(|| text("chat.you").to_string())
        .into_iter()
        .chain(others.map(|member| member.name.to_string()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Reactions with their counts. A click joins in or steps back.
pub fn reaction_row(
    workspace: &Entity<Workspace>,
    target: Reactable,
    reactions: &[Reaction],
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    if reactions.is_empty() {
        return None;
    }
    let data = workspace.read(cx);
    let can_react = target.can_react(data);
    let chips: Vec<_> = reactions
        .iter()
        .enumerate()
        .map(|(ix, reaction)| {
            let label = reaction_label(&reaction.kind, data);
            ReactionChip {
                workspace: workspace.clone(),
                target,
                kind: reaction.kind.clone(),
                glyph: ReactionGlyph::new(&reaction.kind, 1.125, data),
                who: format!("{label}: {}", names(reaction, data)).into(),
                count: reaction.by.len(),
                is_first: ix == 0,
                is_mine: reaction.by.contains(&data.me()),
                can_react,
            }
        })
        .collect();
    Some(h_flex().flex_wrap().gap_1p5().children(chips))
}

/// One reaction and how many people gave it. Its name and theirs show under
/// the pointer and with the keyboard.
#[derive(IntoElement)]
struct ReactionChip {
    workspace: Entity<Workspace>,
    target: Reactable,
    kind: ReactionKind,
    glyph: ReactionGlyph,
    who: SharedString,
    count: usize,
    is_first: bool,
    is_mine: bool,
    can_react: bool,
}

impl RenderOnce for ReactionChip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            workspace,
            target,
            kind,
            glyph,
            who,
            count,
            is_first,
            is_mine,
            can_react,
        } = self;
        let id = target.chip_id(&kind);
        let key = SharedString::from(format!("{id}-focus"));
        let focus = window.use_keyed_state(key, cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let is_named = focus.is_focused(window) && window.last_input_was_keyboard();
        let names = is_named.then(|| render_names(who.clone(), cx));
        let theme = cx.theme();
        let chip = Button::new(id)
            .outline()
            .h_8()
            .px_2()
            .rounded_full()
            .border_color(if is_mine { theme.link } else { theme.border })
            .when(is_mine, |chip| chip.bg(app_tokens(cx).own_message))
            .selected(is_mine)
            .accessibility_label(who.clone())
            .tooltip(who)
            .track_focus(&focus)
            .child(
                h_flex().gap_1p5().child(glyph).child(
                    div()
                        .type_meta()
                        .tabular()
                        .text_color(if is_mine {
                            theme.foreground
                        } else {
                            theme.muted_foreground
                        })
                        .child(count.to_string()),
                ),
            )
            .tab_stop(can_react)
            .when(can_react, |chip| {
                chip.on_click(move |event: &ClickEvent, window, cx| {
                    if is_mine && count == 1 && event.is_keyboard() {
                        // This button is about to go, its neighbour stays.
                        if is_first {
                            window.focus_next(cx);
                        } else {
                            window.focus_prev(cx);
                        }
                    }
                    target.toggle(&workspace, &kind, cx);
                })
            });
        div().relative().child(chip).children(names)
    }
}

fn render_names(who: SharedString, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    deferred(
        div()
            .id("reaction-names")
            .test_support()
            .absolute()
            .bottom_full()
            .left_0()
            .mb_1p5()
            .px_2p5()
            .py_1()
            .rounded(rems(0.5))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .floating(cx)
            .type_meta()
            .whitespace_nowrap()
            .child(who),
    )
    .with_priority(1)
}

/// Opens the six reactions next to each other, and from there every emoji.
#[derive(IntoElement)]
pub struct ReactionPicker {
    workspace: Entity<Workspace>,
    target: Reactable,
    mine: Vec<ReactionKind>,
    is_quiet: bool,
}

impl ReactionPicker {
    pub fn new(
        workspace: &Entity<Workspace>,
        target: Reactable,
        reactions: &[Reaction],
        cx: &App,
    ) -> Self {
        let me = workspace.read(cx).me();
        let mine = reactions
            .iter()
            .filter(|reaction| reaction.by.contains(&me));
        Self {
            workspace: workspace.clone(),
            target,
            mine: mine.map(|reaction| reaction.kind.clone()).collect(),
            is_quiet: false,
        }
    }

    /// Without an outline, next to other buttons that have none.
    pub fn quiet(mut self) -> Self {
        self.is_quiet = true;
        self
    }
}

/// The panel with every emoji, once someone asked for more.
struct More {
    panel: Entity<EmojiPanel>,
    _events: Subscription,
}

impl RenderOnce for ReactionPicker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            workspace,
            target,
            mine,
            is_quiet,
        } = self;
        // The row itself has the keyboard at first, so it hears the arrows.
        let focus = window.use_keyed_state(target.id("react-focus"), cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let more = window.use_keyed_state(target.id("react-more"), cx, |_, _| None::<More>);
        let closed = more.clone();
        Popover::new(target.id("react"))
            .anchor(gpui_kit::Anchor::TopRight)
            .p_1()
            .trigger(
                Button::new(target.id("add-reaction"))
                    .map(|button| {
                        if is_quiet {
                            button.ghost()
                        } else {
                            let theme = cx.theme();
                            button
                                .outline()
                                .bg(theme.popover)
                                .border_color(theme.border)
                        }
                    })
                    .small()
                    .size(TOOL)
                    .icon(AppIcon::FaceSlightlySmilingPlus)
                    .accessibility_label(text("chat.react"))
                    .tooltip(text("chat.react")),
            )
            .track_focus(&focus)
            .on_open_change(move |is_open, _, cx| {
                if !is_open {
                    closed.update(cx, |more, _| *more = None);
                }
            })
            .content(move |_, _, cx| {
                if let Some(more) = more.read(cx) {
                    let panel = more.panel.clone();
                    let field = panel.focus_handle(cx);
                    return div()
                        .p_2()
                        .child(panel)
                        .focus_trap("all-emoji", &field)
                        .into_any_element();
                }
                let row = focus.clone();
                let data = workspace.read(cx);
                let reactions = ReactionKind::ALL
                    .map(|kind| reaction_button(&workspace, target, kind, &mine, data, cx));
                let (workspace, more) = (workspace.clone(), more.clone());
                h_flex()
                    .gap_1()
                    .on_key_down(move |event, window, cx| step_focus(&row, event, window, cx))
                    .children(reactions)
                    .child(
                        Button::new("react-more")
                            .ghost()
                            .size(rems(2.5))
                            .icon(IconName::Plus)
                            .accessibility_label(text("chat.react_more"))
                            .tooltip(text("chat.react_more"))
                            .on_click(cx.listener(move |_, _, window, cx| {
                                let shown = open_all(&workspace, target, window, cx);
                                more.update(cx, |more, cx| {
                                    *more = Some(shown);
                                    cx.notify();
                                });
                            })),
                    )
                    .focus_trap("reactions", &focus)
                    .into_any_element()
            })
    }
}

/// One of the drawn reactions.
fn reaction_button(
    workspace: &Entity<Workspace>,
    target: Reactable,
    kind: ReactionKind,
    mine: &[ReactionKind],
    data: &Workspace,
    cx: &Context<PopoverState>,
) -> Button {
    let label = reaction_label(&kind, data);
    let is_mine = mine.contains(&kind);
    let workspace = workspace.clone();
    Button::new(SharedString::from(format!("react-{kind:?}")))
        .ghost()
        .size(rems(2.5))
        .selected(is_mine)
        .accessibility_label(if is_mine {
            text_with("chat.take_back", "name", &label)
        } else {
            label.clone()
        })
        .tooltip(label)
        .child(ReactionGlyph::new(&kind, 1.5, data))
        .on_click(cx.listener(move |popover, _, window, cx| {
            target.toggle(&workspace, &kind, cx);
            popover.dismiss(window, cx);
        }))
}

/// Puts the panel with every emoji in place of the row.
fn open_all(
    workspace: &Entity<Workspace>,
    target: Reactable,
    window: &mut Window,
    cx: &mut Context<PopoverState>,
) -> More {
    let panel = cx.new(|cx| EmojiPanel::new(workspace.clone(), window, cx));
    let workspace = workspace.clone();
    let events = cx.subscribe_in(&panel, window, move |popover, _, event, window, cx| {
        if let EmojiEvent::Picked(emoji) = event {
            target.toggle(&workspace, &ReactionKind::Emoji(emoji.clone()), cx);
        }
        popover.dismiss(window, cx);
    });
    panel.focus_handle(cx).focus(window, cx);
    More {
        panel,
        _events: events,
    }
}

/// Left and right move between the reactions and stop at the ends.
fn step_focus(row: &FocusHandle, event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    let before = window.focused(cx);
    match event.keystroke.key.as_str() {
        "right" => window.focus_next(cx),
        "left" => window.focus_prev(cx),
        _ => return,
    }
    if !row.contains_focused(window, cx)
        && let Some(before) = before
    {
        before.focus(window, cx);
    }
    cx.stop_propagation();
}
