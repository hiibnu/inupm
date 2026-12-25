//! The teams that a message can call, and the form that makes and changes them.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{
        ActiveTheme, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div, rems,
};
use inupm_channels::PeoplePicker;
use inupm_domain::{MemberId, NameProblem, Permission, Team, TeamId, Workspace, channel_name};
use inupm_ui::{
    AvatarStack, PersonToken, TokenSize, TypeScale, notice, text, text_count, text_with,
    undo_button,
};

use crate::shell::Form;

/// Portraits in a row before the rest becomes a number.
const FACES: usize = 4;

/// Identifies the notification that offers undo.
struct TeamChanged;

pub struct TeamManager {
    workspace: Entity<Workspace>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl TeamManager {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |_, _, cx| cx.notify());
        Self {
            workspace,
            focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    /// Asks for the name and the people of a team, new or known.
    fn open_form(&self, known: Option<TeamId>, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| TeamForm::new(self.workspace.clone(), known, window, cx));
        let (field, manager) = (form.clone(), cx.weak_entity());
        let (title, confirm) = if known.is_some() {
            ("team.edit_title", "chat.save")
        } else {
            ("team.new_title", "team.create")
        };
        Form {
            title: text(title),
            confirm,
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let Some((name, people)) = form.update(cx, |form, cx| form.answer(window, cx))
                else {
                    return false;
                };
                // An error means the window closed.
                _ = manager.update(cx, |manager, cx| {
                    manager.save(known, &name, &people, window, cx);
                });
                true
            }),
        }
        .open(window, cx);
    }

    fn save(
        &self,
        known: Option<TeamId>,
        name: &str,
        people: &[MemberId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The form accepts only names that are free.
        let before = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            if let Some(id) = known {
                workspace.change_team(id, name, people).ok().flatten()
            } else {
                // An error means the name was taken meanwhile.
                _ = workspace.create_team(name, people);
                None
            }
        });
        if let Some(before) = before {
            self.offer_undo("team.changed", before, window, cx);
        }
    }

    fn delete(&self, id: TeamId, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.delete_team(id)
        });
        if let Some(before) = before {
            // Its buttons are gone.
            self.focus.focus(window, cx);
            self.offer_undo("team.deleted", before, window, cx);
        }
    }

    fn offer_undo(
        &self,
        words: &'static str,
        before: Team,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let (id, name) = (before.id, before.name.clone());
        let undo = notice(move || text_with(words, "name", &name))
            .id1::<TeamChanged>(("team-changed", id.0))
            .action(undo_button("undo-team", move |window, cx| {
                let is_back = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    workspace.restore_team(&before)
                });
                if !is_back {
                    let may_manage = workspace.read(cx).may(Permission::ManageTeamsAndEmoji);
                    let why = if may_manage {
                        "team.not_back"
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

    fn render_row(&self, team: &Team, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let id = team.id;
        let theme = cx.theme();
        let people: Vec<_> = team
            .members
            .iter()
            .filter_map(|it| data.member(*it))
            .collect();
        let names = people.iter().map(|it| data.mention_name(it));
        let names = names.collect::<Vec<_>>().join(", ");
        let faces = people.iter().take(FACES);
        let faces = faces.map(|it| PersonToken::new(it).size(TokenSize::Small));
        let count = text_count("mention.one_person", "mention.people", people.len() as u64);
        let more = people.len().saturating_sub(FACES);
        let button = |key: &'static str, icon: AppIcon, label: &str| {
            let label = text_with(label, "name", &team.name);
            Button::new((key, id.0))
                .ghost()
                .icon(Icon::new(icon).text_color(theme.muted_foreground))
                .accessibility_label(label.clone())
                .tooltip(label)
        };
        h_flex()
            .id(("team", id.0))
            .test_support()
            .px_3()
            .py_3()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_2()
                            .type_row()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(SharedString::from(format!("@{}", team.name))),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .type_meta()
                                    .tabular()
                                    .text_color(theme.muted_foreground)
                                    .child(count),
                            ),
                    )
                    .child(
                        div()
                            .pt_0p5()
                            .type_meta()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(names),
                    ),
            )
            .child(AvatarStack::new(faces.collect(), more, theme.background))
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .child(
                        button("edit-team", AppIcon::Pencil, "team.edit").on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.open_form(Some(id), window, cx);
                            },
                        )),
                    )
                    .child(
                        button("delete-team", AppIcon::Trash, "team.delete").on_click(
                            cx.listener(move |this, _, window, cx| this.delete(id, window, cx)),
                        ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for TeamManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let teams = self.workspace.read(cx).teams();
        let is_empty = teams.is_empty();
        let rows: Vec<_> = teams.iter().map(|it| self.render_row(it, cx)).collect();
        let theme = cx.theme();
        v_flex()
            .id("team-manager")
            .test_support()
            .track_focus(&self.focus)
            .gap_1()
            .children(rows)
            .children(is_empty.then(|| {
                div()
                    .px_3()
                    .type_row()
                    .text_color(theme.muted_foreground)
                    .child(text("team.none"))
            }))
            .child(
                h_flex().px_3().pt_4().child(
                    Button::new("new-team")
                        .secondary()
                        .icon(IconName::Plus)
                        .label(text("team.new"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_form(None, window, cx);
                        })),
                ),
            )
    }
}

/// The name and the people of one team.
struct TeamForm {
    workspace: Entity<Workspace>,
    known: Option<TeamId>,
    name: Entity<InputState>,
    people: Entity<PeoplePicker>,
    /// Someone tried to go on without a name, or without anyone.
    is_checked: bool,
    _subscriptions: [Subscription; 2],
}

impl TeamForm {
    fn new(
        workspace: Entity<Workspace>,
        known: Option<TeamId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let data = workspace.read(cx);
        let team = known.and_then(|id| data.team(id));
        let name = team.map_or_default(|team| SharedString::from(&team.name));
        let members = team.map_or_else(|| vec![data.me()], |team| team.members.clone());
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("team.name_hint"))
                .default_value(name)
        });
        let people = cx.new(|cx| {
            let workspace = workspace.clone();
            PeoplePicker::new(workspace, Vec::new(), "channel.find_people", window, cx)
                .starting_with(members, cx)
        });
        let subscriptions = [
            cx.subscribe(&name, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe(&people, |_, _, cx| cx.notify()),
        ];
        Self {
            workspace,
            known,
            name,
            people,
            is_checked: false,
            _subscriptions: subscriptions,
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| name.focus(window, cx));
    }

    fn check(&self, cx: &App) -> Result<String, NameProblem> {
        let typed = self.name.read(cx).value();
        self.workspace.read(cx).check_team_name(&typed, self.known)
    }

    /// The finished team. If something is missing, the form says what and the
    /// keyboard goes there.
    fn answer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(String, Vec<MemberId>)> {
        self.is_checked = true;
        cx.notify();
        let Ok(name) = self.check(cx) else {
            self.focus(window, cx);
            return None;
        };
        let people = self.people.read(cx).picked().to_vec();
        if people.is_empty() {
            self.people.update(cx, |it, cx| it.focus(window, cx));
            return None;
        }
        Some((name, people))
    }
}

impl Render for TeamForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let typed = self.name.read(cx).value();
        let note = match self.check(cx) {
            Err(NameProblem::Taken) => Some((danger, text("team.name_taken"))),
            Err(NameProblem::TooLong) => Some((danger, text("channel.name_too_long"))),
            Err(NameProblem::Missing) if self.is_checked => {
                Some((danger, text("team.name_missing")))
            }
            Err(NameProblem::NotAllowed) => Some((danger, text("name.not_allowed"))),
            Err(NameProblem::Missing) => None,
            Ok(_) if channel_name(&typed) == *typed => None,
            Ok(name) => Some((muted, text_with("team.name_becomes", "name", &name))),
        };
        let is_alone = self.is_checked && self.people.read(cx).picked().is_empty();
        let label = |key: &str| {
            div()
                .type_row()
                .font_weight(FontWeight::MEDIUM)
                .child(text(key))
        };
        let line =
            |(ink, words): (Hsla, SharedString)| div().type_meta().text_color(ink).child(words);
        v_flex()
            .pt_2()
            .gap_5()
            .child(
                v_flex()
                    .gap_2()
                    .child(label("team.name"))
                    .child(Input::new(&self.name).large().aria_label(text("team.name")))
                    .children(note.map(line)),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(label("team.people"))
                    .child(div().min_h(rems(4.)).child(self.people.clone()))
                    .children(is_alone.then(|| line((danger, text("channel.people_missing"))))),
            )
    }
}
