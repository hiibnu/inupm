//! The emoji that people here added: a picture from this computer and a name.

use std::path::PathBuf;

use gpui_kit::{
    AnyElement, AppContext, Context, Entity, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, ParentElement, PathPromptOptions, Render, SharedString, Styled, Subscription,
    TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{
        ActiveTheme, Icon, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        v_flex,
    },
    div, rems,
};
use inupm_domain::{
    CustomEmoji, Emoji, EmojiId, EmojiProblem, Permission, Picture, Workspace, emoji_name,
};
use inupm_ui::{
    EmojiGlyph, PictureGlyph, TypeScale, ask_for_paths, can_draw, emoji_for_others, notice,
    soft_input, text, text_with, undo_button,
};

use crate::pages::CloseEntry;

pub const EMOJI_CONTEXT: &str = "EmojiManager";

/// Identifies the notification that offers undo.
struct EmojiDeleted;

pub struct EmojiManager {
    workspace: Entity<Workspace>,
    /// The picture that gets a name.
    chosen: Option<Picture>,
    name: Entity<InputState>,
    /// Why the last file cannot be used.
    problem: Option<EmojiProblem>,
    /// Someone tried to go on without a name.
    is_missing: bool,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EmojiManager {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(text("emoji.name_hint")));
        let subscriptions = [
            cx.observe(&workspace, |_, _, cx| cx.notify()),
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.is_missing = false;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.add(window, cx),
                _ => {}
            }),
        ];
        Self {
            workspace,
            chosen: None,
            name,
            problem: None,
            is_missing: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Asks for a file with the window of the system.
    fn choose_file(window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(text("emoji.choose")),
        };
        let paths = ask_for_paths(options, cx);
        cx.spawn_in(window, async move |this, cx| {
            // Without an answer the person changed their mind.
            let Some(paths) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = cx.background_executor().spawn(async move { load(&path) });
            let (hint, picture) = read.await;
            // An error means the window closed.
            _ = this.update_in(cx, |this, window, cx| {
                this.take(&hint, picture, window, cx);
            });
        })
        .detach();
    }

    /// Goes on with a picture, or says why it cannot be used.
    pub fn take(
        &mut self,
        hint: &str,
        picture: Result<Picture, EmojiProblem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let picture = picture.and_then(|picture| {
            if self.workspace.read(cx).is_on_server() {
                emoji_for_others(&picture, cx)
            } else if can_draw(&picture, cx) {
                Ok(picture)
            } else {
                Err(EmojiProblem::NoPicture)
            }
        });
        match picture {
            Ok(picture) => {
                self.problem = None;
                self.chosen = Some(picture);
                let hint = SharedString::from(emoji_name(hint));
                self.name.update(cx, |name, cx| {
                    name.set_value(hint, window, cx);
                    name.focus(window, cx);
                });
            }
            Err(problem) => self.problem = Some(problem),
        }
    }

    pub(crate) fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picture) = self.chosen.clone() else {
            return;
        };
        let typed = self.name.read(cx).value();
        let added = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.add_emoji(&typed, picture)
        });
        match added {
            Ok(_) => self.drop_picture(window, cx),
            Err(problem) => {
                self.is_missing = problem == EmojiProblem::Missing;
                self.name.update(cx, |name, cx| name.focus(window, cx));
            }
        }
        cx.notify();
    }

    fn drop_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = None;
        self.is_missing = false;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn delete(&self, id: EmojiId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let Some(name) = data.any_custom_emoji(id).map(|it| it.name.clone()) else {
            return;
        };
        let is_gone = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.delete_emoji(id)
        });
        if !is_gone {
            return;
        }
        // Its button is gone.
        self.focus.focus(window, cx);
        let workspace = self.workspace.clone();
        let undo = notice(move || text_with("emoji.deleted", "name", &name))
            .id1::<EmojiDeleted>(("emoji-deleted", id.0))
            .action(undo_button("undo-emoji", move |window, cx| {
                let is_back = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    workspace.restore_emoji(id)
                });
                if !is_back {
                    let may_manage = workspace.read(cx).may(Permission::ManageEmoji);
                    let why = if may_manage {
                        "emoji.not_back"
                    } else {
                        "name.not_allowed"
                    };
                    let sorry = notice(move || text(why)).autohide(true);
                    window.push_notification(sorry, cx);
                }
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    fn render_row(&self, emoji: &CustomEmoji, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let id = emoji.id;
        let muted = cx.theme().muted_foreground;
        let by = data.member(emoji.by);
        let by = by.map_or_default(|it| text_with("emoji.by", "name", &it.name));
        let label = text_with("emoji.delete", "name", &emoji.name);
        h_flex()
            .id(("custom-emoji", id.0))
            .test_support()
            .px_3()
            .py_2()
            .gap_4()
            .child(EmojiGlyph::new(&Emoji::Custom(id), 2., data))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .type_row()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(SharedString::from(format!(":{}:", emoji.name))),
                    )
                    .child(div().type_meta().truncate().text_color(muted).child(by)),
            )
            .child(
                Button::new(("delete-emoji", id.0))
                    .ghost()
                    .icon(Icon::new(AppIcon::Trash).text_color(muted))
                    .accessibility_label(label.clone())
                    .tooltip(label)
                    .on_click(cx.listener(move |this, _, window, cx| this.delete(id, window, cx))),
            )
            .into_any_element()
    }

    /// The chosen picture at the size of a reaction and of the list, and its
    /// name.
    fn render_new(&self, picture: &Picture, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let typed = self.name.read(cx).value();
        let note = match self.workspace.read(cx).check_emoji_name(&typed) {
            Err(EmojiProblem::Taken) => Some((theme.danger, text("emoji.name_taken"))),
            Err(EmojiProblem::TooLong) => Some((theme.danger, text("emoji.name_too_long"))),
            Err(_) if self.is_missing => Some((theme.danger, text("emoji.name_missing"))),
            Err(_) => None,
            Ok(name) => Some((
                theme.muted_foreground,
                text_with("emoji.name_becomes", "name", &name),
            )),
        };
        v_flex()
            .mx_3()
            .p_4()
            .gap_4()
            .rounded(rems(1.))
            .bg(theme.muted)
            .child(
                h_flex()
                    .items_start()
                    .gap_4()
                    .child(PictureGlyph::new(picture.clone(), 2.75))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                soft_input(&self.name, cx)
                                    .bg(theme.background)
                                    .aria_label(text("emoji.name")),
                            )
                            .children(note.map(|(ink, words)| {
                                div().type_meta().text_color(ink).child(words)
                            })),
                    ),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("drop-emoji")
                            .ghost()
                            .label(text("chat.cancel"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.drop_picture(window, cx);
                            })),
                    )
                    .child(
                        Button::new("add-emoji")
                            .primary()
                            .label(text("emoji.add"))
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                    ),
            )
    }
}

/// The name of a file without its ending, and what is in it.
fn load(path: &PathBuf) -> (String, Result<Picture, EmojiProblem>) {
    /// Nothing larger is worth reading.
    const MOST: u64 = 8 * 1024 * 1024;
    let hint = path
        .file_stem()
        .map_or_default(|it| it.to_string_lossy().into_owned());
    let is_huge = std::fs::metadata(path).is_ok_and(|file| file.len() > MOST);
    let picture = if is_huge {
        Err(EmojiProblem::TooLarge)
    } else {
        std::fs::read(path)
            .map_err(|_| EmojiProblem::NoPicture)
            .and_then(Picture::read)
    };
    (hint, picture)
}

impl Render for EmojiManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let emoji = self.workspace.read(cx).custom_emoji();
        let is_empty = emoji.is_empty();
        let rows: Vec<_> = emoji.iter().map(|it| self.render_row(it, cx)).collect();
        let theme = cx.theme();
        let problem = self.problem.map(|problem| match problem {
            EmojiProblem::TooLarge => text("emoji.too_large"),
            _ => text("emoji.no_picture"),
        });
        let choose = self.chosen.is_none().then(|| {
            v_flex()
                .px_3()
                .pt_4()
                .gap_2()
                .items_start()
                .child(
                    Button::new("choose-picture")
                        .secondary()
                        .icon(AppIcon::ImagePlus)
                        .label(text("emoji.choose_more"))
                        .on_click(cx.listener(|_, _, window, cx| {
                            Self::choose_file(window, cx);
                        })),
                )
                .child(match problem {
                    Some(problem) => div().type_meta().text_color(theme.danger).child(problem),
                    None => div()
                        .type_meta()
                        .text_color(theme.muted_foreground)
                        .child(text("emoji.limits")),
                })
        });
        let new = self.chosen.as_ref().map(|it| self.render_new(it, cx));
        v_flex()
            .id("emoji-manager")
            .test_support()
            .key_context(EMOJI_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CloseEntry, window, cx| {
                if this.chosen.is_some() {
                    this.drop_picture(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .gap_1()
            .children(rows)
            .children(is_empty.then(|| {
                div()
                    .px_3()
                    .type_row()
                    .text_color(theme.muted_foreground)
                    .child(text("emoji.none_yet"))
            }))
            .children(new.map(|new| div().pt_3().child(new)))
            .children(choose)
    }
}
