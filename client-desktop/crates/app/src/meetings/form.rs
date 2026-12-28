//! The form that plans a meeting, or changes one.

use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState, Textarea, TextareaState},
        menu::DropdownMenu,
        v_flex,
    },
    div, point, px, rems,
};
use inupm_channels::PeoplePicker;
use inupm_domain::{
    Capability, ConversationId, ConversationKind, Dates, Due, LENGTHS, Meeting, MeetingId,
    MeetingPlan, MeetingProblem, MemberId, Moment, RoomId, Workspace,
};
use inupm_tasks::{Calendar, DateField, Spot, menus::Floating, note_bounds};
use inupm_ui::{Choices, TypeScale, choose, length_label, plan_title, text, text_with};

use super::room_name;

/// The minutes that a new meeting takes.
const USUAL: u32 = 30;

pub struct MeetingForm {
    workspace: Entity<Workspace>,
    /// The meeting to change.
    known: Option<MeetingId>,
    at: Moment,
    minutes: u32,
    room: Option<RoomId>,
    title: Entity<InputState>,
    note: Entity<TextareaState>,
    people: Entity<PeoplePicker>,
    is_mine: bool,
    problem: Option<MeetingProblem>,
    spot: Spot,
    when_focus: FocusHandle,
    calendar: Option<Floating>,
    _subscription: Subscription,
}

impl MeetingForm {
    pub fn new(
        workspace: Entity<Workspace>,
        chat: ConversationId,
        known: Result<&Meeting, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (known, title) = match known {
            Ok(meeting) => (Some(meeting), SharedString::from(&meeting.title)),
            Err(title) => (None, title.into()),
        };
        let data = workspace.read(cx);
        let me = data.me();
        let there = data.conversation(chat);
        let members = there.map_or_default(|chat| chat.members.clone());
        // Others cannot see the conversation, so they could not come.
        let elsewhere = data.members().iter().map(|member| member.id);
        let mut without: Vec<MemberId> = elsewhere.filter(|id| !members.contains(id)).collect();
        // Whoever planned it stays in it, also when someone else changes it.
        let planner = known.map_or(me, |meeting| meeting.by);
        without.push(planner);
        let is_small = there.is_some_and(|chat| chat.kind != ConversationKind::Channel);
        let guests = match known {
            Some(meeting) => meeting.people.clone(),
            None if is_small => members,
            None => Vec::new(),
        };
        let guests = guests.into_iter().filter(|id| *id != planner).collect();
        let at = known.map_or_else(|| usual_time(data.now()), |meeting| meeting.at);
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("meeting.title"))
                .default_value(title)
        });
        let note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(text("meeting.note_hint"))
                .default_value(known.map_or_default(|it| SharedString::from(&it.note)))
        });
        let people = cx.new(|cx| {
            let find = "channel.find_people";
            PeoplePicker::new(workspace.clone(), without, find, window, cx)
                .compact()
                .starting_with(guests, cx)
        });
        Self {
            _subscription: cx.observe(&people, |_, _, cx| cx.notify()),
            workspace,
            known: known.map(|meeting| meeting.id),
            at,
            minutes: known.map_or(USUAL, |meeting| meeting.minutes),
            room: known.and_then(|meeting| meeting.room),
            title,
            note,
            people,
            is_mine: planner == me,
            problem: None,
            spot: Spot::default(),
            when_focus: cx.focus_handle().tab_stop(true),
            calendar: None,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |title, cx| title.focus(window, cx));
    }

    pub fn plan(&self, cx: &App) -> MeetingPlan {
        MeetingPlan {
            title: self.title.read(cx).value().into(),
            at: self.at,
            minutes: self.minutes,
            people: self.people.read(cx).picked().to_vec(),
            room: self.room,
            note: self.note.read(cx).value().into(),
        }
    }

    /// Says what is wrong and goes there.
    pub fn refuse(&mut self, problem: MeetingProblem, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        match problem {
            MeetingProblem::NoTitle | MeetingProblem::LongTitle => self.focus(window, cx),
            MeetingProblem::LongNote => {
                self.note.update(cx, |note, cx| note.focus(window, cx));
            }
            MeetingProblem::Past | MeetingProblem::TooFar => self.when_focus.focus(window, cx),
            MeetingProblem::RoomTaken | MeetingProblem::Closed => {}
        }
        cx.notify();
    }

    fn change(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Self)) {
        edit(self);
        self.problem = None;
        cx.notify();
    }

    fn open_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = self.spot.get() else {
            return;
        };
        let dates = Dates {
            start: None,
            due: Some(Due::at(self.at)),
        };
        let form = cx.weak_entity();
        self.calendar = Some(Calendar::open(
            button.bottom_left() + point(px(0.), px(4.)),
            (self.workspace.read(cx).now(), dates, DateField::Until),
            self.when_focus.clone(),
            window,
            cx,
            |this: &mut Self| this.calendar = None,
            move |dates, _, cx| {
                if let Some(due) = dates.due {
                    // An error means the dialog closed.
                    _ = form.update(cx, |form, cx| {
                        form.change(cx, |form| form.at = due.moment());
                    });
                }
            },
        ));
        cx.notify();
    }

    fn complaint(&self, about: &[MeetingProblem], cx: &App) -> Option<impl IntoElement + use<>> {
        let problem = self.problem.filter(|problem| about.contains(problem))?;
        let words = match problem {
            MeetingProblem::NoTitle => "meeting.title_missing",
            MeetingProblem::LongTitle => "meeting.title_long",
            MeetingProblem::LongNote => "meeting.note_long",
            MeetingProblem::Past => "meeting.past",
            MeetingProblem::TooFar => "meeting.far",
            MeetingProblem::RoomTaken => "meeting.room_taken",
            MeetingProblem::Closed => "meeting.closed",
        };
        Some(
            div()
                .id("meeting-problem")
                .test_support()
                .role(Role::Alert)
                .type_meta()
                .text_color(cx.theme().danger)
                .child(text(words)),
        )
    }

    fn render_when(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let value = plan_title(self.at, self.workspace.read(cx).now());
        let button = choice("meeting-when", "meeting.when", value, cx)
            .track_focus(&self.when_focus)
            .on_click(cx.listener(|this, _, window, cx| this.open_calendar(window, cx)));
        let field = h_flex()
            .relative()
            .child(note_bounds(&self.spot))
            .child(button);
        line(AppIcon::Calendar, "meeting.when", field, cx)
    }

    fn render_length(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let mut lengths: Vec<u32> = LENGTHS.to_vec();
        // Someone may have planned another one elsewhere.
        if !lengths.contains(&self.minutes) {
            lengths.push(self.minutes);
            lengths.sort_unstable();
        }
        let choices: Choices<u32> = lengths
            .into_iter()
            .map(|it| (it, length_label(it)))
            .collect();
        let (current, form) = (self.minutes, cx.weak_entity());
        let button = choice(
            "meeting-length",
            "meeting.length",
            length_label(current),
            cx,
        )
        .dropdown_menu(move |menu, _, _| {
            let form = form.clone();
            choose(menu, &choices, current, move |minutes, _, cx| {
                // An error means the dialog closed.
                _ = form.update(cx, |form, cx| {
                    form.change(cx, |form| form.minutes = minutes);
                });
            })
        });
        line(AppIcon::Clock, "meeting.length", button, cx)
    }

    fn render_room(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let rooms = data.meeting_rooms(&self.plan(cx), self.known);
        let mut choices: Choices<Option<RoomId>> = vec![(None, text("meeting.no_room"))];
        choices.extend(rooms.into_iter().map(|(room, is_free)| {
            let name = room_name(Some(room), data);
            let name = if is_free {
                name
            } else {
                text_with("meeting.taken", "room", &name)
            };
            (Some(room), name)
        }));
        let (current, form) = (self.room, cx.weak_entity());
        let value = room_name(current, data);
        let button =
            choice("meeting-room", "meeting.room", value, cx).dropdown_menu(move |menu, _, _| {
                let form = form.clone();
                choose(menu, &choices, current, move |room, _, cx| {
                    // An error means the dialog closed.
                    _ = form.update(cx, |form, cx| {
                        form.change(cx, |form| form.room = room);
                    });
                })
            });
        line(AppIcon::DoorOpen, "meeting.room", button, cx)
    }
}

/// The next full half hour that leaves people time to come, during the day.
fn usual_time(now: Moment) -> Moment {
    let soon = now.plus_minutes(60 - now.minute() % 30);
    if soon.day() == now.day() && soon.hour() < 17 {
        soon
    } else {
        now.next_mornings().0
    }
}

fn choice(id: &'static str, name: &str, value: SharedString, cx: &App) -> Button {
    let muted = cx.theme().muted_foreground;
    Button::new(id)
        .ghost()
        .accessibility_label(format!("{}: {value}", text(name)))
        .child(
            h_flex()
                .gap_2()
                .tabular()
                .child(value)
                .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
        )
}

fn line<E: IntoElement>(
    icon: AppIcon,
    label: &str,
    value: E,
    cx: &App,
) -> impl IntoElement + use<E> {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .min_h(rems(2.5))
        .gap_3()
        .type_row()
        .child(Icon::new(icon).small().text_color(muted))
        .child(
            div()
                .flex_none()
                .w(rems(6.))
                .text_color(muted)
                .child(text(label)),
        )
        .child(value)
}

impl Render for MeetingForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let has_rooms = self.workspace.read(cx).offers(Capability::Office);
        let title = [MeetingProblem::NoTitle, MeetingProblem::LongTitle];
        let people = if self.is_mine {
            "meeting.people"
        } else {
            "meeting.people_only"
        };
        let others = [
            MeetingProblem::Past,
            MeetingProblem::TooFar,
            MeetingProblem::RoomTaken,
            MeetingProblem::Closed,
        ];
        v_flex()
            .id("meeting-form")
            .test_support()
            .test_support()
            .pt_2()
            .gap_4()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Input::new(&self.title)
                            .large()
                            .aria_label(text("meeting.title")),
                    )
                    .children(self.complaint(&title, cx)),
            )
            .child(
                v_flex()
                    .child(self.render_when(cx))
                    .child(self.render_length(cx))
                    .children(has_rooms.then(|| self.render_room(cx)))
                    .children(self.complaint(&others, cx)),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(Textarea::new(&self.note).aria_label(text("meeting.note")))
                    .children(self.complaint(&[MeetingProblem::LongNote], cx)),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(div().type_meta().text_color(muted).child(text(people)))
                    .child(self.people.clone()),
            )
            .children(self.calendar.as_ref().map(Floating::render))
    }
}
