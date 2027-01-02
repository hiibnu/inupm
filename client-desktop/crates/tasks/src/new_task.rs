use gpui_kit::{
    App, AppContext, ClickEvent, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState, Textarea, TextareaState},
        menu::{DropdownMenu, PopupMenu},
        v_flex,
    },
    div, point,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{
    Capability, Dates, Due, Repeat, TagId, TaskDraft, TemplateId, Weekdays, Workspace, markup,
};
use inupm_ui::{TypeScale, date_label, due_date_label, text, text_count, text_with};

use crate::{
    Calendar, DateField, Spot, TagPicker, WeekdayPicker,
    labels::repeat_label,
    menus::{self, Choices, Floating, More},
    note_bounds, tag_names, tag_pills,
};

/// The form for a new task. The caller puts it in a dialog and reads
/// [`NewTask::draft`] when it is confirmed.
pub struct NewTask {
    workspace: Entity<Workspace>,
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    /// Everything but the texts, which their fields own.
    draft: TaskDraft,
    /// What was there before a template filled the form.
    plain: Option<TaskDraft>,
    is_title_missing: bool,
    /// Where the button for the due date is, to open the calendar there.
    due_spot: Spot,
    due_focus: FocusHandle,
    start_spot: Spot,
    start_focus: FocusHandle,
    calendar: Option<Floating>,
    repeat_spot: Spot,
    repeat_focus: FocusHandle,
    repeat_menu: Option<Floating>,
    tags_spot: Spot,
    tags_focus: FocusHandle,
    tag_picker: Option<Floating>,
    /// The pointer went down while the list was open, so it is closing.
    closes_tags: bool,
}

impl NewTask {
    pub fn new(
        workspace: Entity<Workspace>,
        draft: TaskDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("task.title_hint"))
                .default_value(draft.title.clone())
        });
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(text("task.add_description"))
                .default_value(draft.description.clone())
        });
        Self {
            workspace,
            title,
            description,
            draft,
            plain: None,
            is_title_missing: false,
            due_spot: Spot::default(),
            due_focus: cx.focus_handle().tab_stop(true),
            start_spot: Spot::default(),
            start_focus: cx.focus_handle().tab_stop(true),
            calendar: None,
            repeat_spot: Spot::default(),
            repeat_focus: cx.focus_handle().tab_stop(true),
            repeat_menu: None,
            tags_spot: Spot::default(),
            tags_focus: cx.focus_handle().tab_stop(true),
            tag_picker: None,
            closes_tags: false,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |title, cx| title.focus(window, cx));
    }

    /// The finished draft. Without a title, or if the project was archived
    /// meanwhile, the form explains what is missing.
    pub fn draft(&mut self, cx: &mut Context<Self>) -> Option<TaskDraft> {
        let title = self.title.read(cx).value();
        self.is_title_missing = title.trim().is_empty();
        cx.notify();
        let is_open = self.workspace.read(cx).can_work_in(self.draft.project);
        (!self.is_title_missing && is_open).then(|| self.typed(cx))
    }

    /// The draft with the texts of the fields.
    fn typed(&self, cx: &App) -> TaskDraft {
        TaskDraft {
            title: self.title.read(cx).value().into(),
            description: self.description.read(cx).value().into(),
            ..self.draft.clone()
        }
    }

    /// Takes over what a template says, or returns to what was there before.
    pub fn use_template(
        &mut self,
        template: Option<TemplateId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if template == self.draft.template {
            return;
        }
        let typed = self.typed(cx);
        // The project may have changed since, and then so did what it offers.
        let kept = self.plain.take();
        let kept = kept.filter(|plain| plain.project == typed.project);
        let plain = kept.unwrap_or(typed);
        let draft = template.and_then(|id| self.workspace.read(cx).draft_from(id));
        self.draft = match draft {
            Some(draft) => {
                self.plain = Some(plain);
                draft
            }
            None => plain,
        };
        let (title, description) = (self.draft.title.clone(), self.draft.description.clone());
        self.title
            .update(cx, |field, cx| field.set_value(title, window, cx));
        self.description
            .update(cx, |field, cx| field.set_value(description, window, cx));
        cx.notify();
    }

    /// A field that takes one of a few values.
    fn choice<T: Copy + PartialEq + 'static>(
        id: &'static str,
        icon: AppIcon,
        name: &str,
        choices: Choices<T>,
        current: T,
        set: fn(&mut TaskDraft, T),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<T> {
        let form = cx.entity().downgrade();
        let value = choices
            .iter()
            .find(|(choice, _)| *choice == current)
            .map_or_default(|(_, name): &(T, SharedString)| name.clone());
        let menu = move |menu: PopupMenu, _: &mut Window, _: &mut App| {
            let form = form.clone();
            menus::choose(menu, &choices, current, move |value, _, cx| {
                // An error means the dialog closed.
                _ = form.update(cx, |form, cx| {
                    set(&mut form.draft, value);
                    cx.notify();
                });
            })
        };
        Self::field(Button::new(id), icon, name, &value, None, menu, cx)
    }

    fn due_field(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let form = cx.entity().downgrade();
        let now = self.workspace.read(cx).now();
        let due = self.draft.due;
        let value = due.map_or_else(|| text("task.no_due"), |due| due_date_label(due, now));
        let more = menus::beyond_days(self.workspace.read(cx));
        let menu = move |menu: PopupMenu, _: &mut Window, _: &mut App| {
            let (picked, calendar) = (form.clone(), form.clone());
            menus::choose_due(
                menu,
                now,
                due,
                more,
                move |due, _, cx| {
                    // An error means the dialog closed.
                    _ = picked.update(cx, |form, cx| form.set_due(due, cx));
                },
                move |more, window, cx| {
                    // An error means the dialog closed.
                    _ = calendar.update(cx, |form, cx| match more {
                        More::Day(field) => form.open_calendar(field, window, cx),
                        More::Repeat => Self::after_menu(window, cx, Self::open_repeat),
                    });
                },
            )
        };
        Self::field(
            Button::new("new-task-due").track_focus(&self.due_focus),
            AppIcon::CalendarDays,
            "task.due",
            &value,
            Some(&self.due_spot),
            menu,
            cx,
        )
    }

    /// Only once there is a start, because most tasks have none.
    fn start_field(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let day = date_label(self.draft.start?, self.workspace.read(cx).now());
        let label = text("date.start");
        let muted = cx.theme().muted_foreground;
        let button = Button::new("new-task-start")
            .track_focus(&self.start_focus)
            .ghost()
            .child(
                h_flex()
                    .gap_2()
                    .child(day.clone())
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
            .accessibility_label(format!("{label}: {day}"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_calendar(DateField::Start, window, cx);
            }));
        let spot = Some(&self.start_spot);
        Some(Self::line(AppIcon::CalendarRange, label, button, spot, cx))
    }

    /// Only once it repeats, like the start.
    fn repeat_field(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let value = repeat_label(self.draft.repeat?);
        let label = text("repeat.title");
        let muted = cx.theme().muted_foreground;
        let button = Button::new("new-task-repeat")
            .track_focus(&self.repeat_focus)
            .ghost()
            .child(
                h_flex()
                    .gap_2()
                    .child(value.clone())
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
            .accessibility_label(format!("{label}: {value}"))
            .on_click(cx.listener(|this, _, window, cx| this.open_repeat(window, cx)));
        let spot = Some(&self.repeat_spot);
        Some(Self::line(AppIcon::Repeat, label, button, spot, cx))
    }

    /// A menu first gives the keyboard back to its button.
    fn after_menu(
        window: &mut Window,
        cx: &mut Context<Self>,
        then: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) {
        cx.defer_in(window, move |_, window, cx| cx.defer_in(window, then));
    }

    /// Where the rhythm is chosen: at its own button, once there is one.
    fn repeat_place(&self) -> Option<(gpui_kit::Point<gpui_kit::Pixels>, FocusHandle)> {
        let (spot, home) = if self.draft.repeat.is_some() {
            (&self.repeat_spot, &self.repeat_focus)
        } else {
            (&self.due_spot, &self.due_focus)
        };
        let button = spot.get().or_else(|| self.due_spot.get())?;
        Some((button.bottom_left() + point(px(0.), px(4.)), home.clone()))
    }

    fn open_repeat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((at, home)) = self.repeat_place() else {
            return;
        };
        let day = menus::repeat_day(self.draft.due, self.workspace.read(cx).now());
        let (current, form) = (self.draft.repeat, cx.weak_entity());
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            let picked = form.clone();
            let pick = move |repeat, _: &mut Window, cx: &mut App| {
                // An error means the dialog closed.
                _ = picked.update(cx, |form, cx| form.set_repeat(repeat, cx));
            };
            menus::choose_repeat(menu, current, day, pick, move |days, window, cx| {
                // An error means the dialog closed.
                _ = form.update(cx, |form, cx| {
                    form.set_repeat(Some(Repeat::On(days)), cx);
                    cx.defer_in(window, move |_, window, cx| {
                        cx.defer_in(window, move |form, window, cx| {
                            form.open_weekdays(days, window, cx);
                        });
                    });
                });
            })
        });
        let clear = |this: &mut Self| this.repeat_menu = None;
        self.repeat_menu = Some(Floating::open(at, menu, window, cx, home, clear));
        cx.notify();
    }

    fn open_weekdays(&mut self, days: Weekdays, window: &mut Window, cx: &mut Context<Self>) {
        let Some((at, home)) = self.repeat_place() else {
            return;
        };
        let form = cx.weak_entity();
        self.repeat_menu = Some(WeekdayPicker::open(
            at,
            days,
            home,
            window,
            cx,
            |this: &mut Self| this.repeat_menu = None,
            move |days, _, cx| {
                // An error means the dialog closed.
                _ = form.update(cx, |form, cx| form.set_repeat(Some(Repeat::On(days)), cx));
            },
        ));
        cx.notify();
    }

    fn set_repeat(&mut self, repeat: Option<Repeat>, cx: &mut Context<Self>) {
        self.draft.repeat = repeat;
        cx.notify();
    }

    fn dates(&self) -> Dates {
        Dates {
            start: self.draft.start,
            due: self.draft.due,
        }
    }

    fn set_dates(&mut self, dates: Dates, cx: &mut Context<Self>) {
        (self.draft.start, self.draft.due) = (dates.start, dates.due);
        cx.notify();
    }

    fn set_due(&mut self, due: Option<Due>, cx: &mut Context<Self>) {
        self.set_dates(self.dates().due_on(due), cx);
    }

    fn open_calendar(&mut self, field: DateField, window: &mut Window, cx: &mut Context<Self>) {
        // Below its own button, once there is one.
        let has_start = field == DateField::Start && self.draft.start.is_some();
        let (spot, home) = if has_start {
            (&self.start_spot, &self.start_focus)
        } else {
            (&self.due_spot, &self.due_focus)
        };
        let Some(button) = spot.get() else {
            return;
        };
        let form = cx.entity().downgrade();
        self.calendar = Some(Calendar::open(
            button.bottom_left() + point(px(0.), px(4.)),
            (self.workspace.read(cx).now(), self.dates(), field),
            home.clone(),
            window,
            cx,
            |this: &mut Self| this.calendar = None,
            move |dates, _, cx| {
                // An error means the dialog closed.
                _ = form.update(cx, |form, cx| form.set_dates(dates, cx));
            },
        ));
        cx.notify();
    }

    fn field<M>(
        button: Button,
        icon: AppIcon,
        name: &str,
        value: &SharedString,
        spot: Option<&Spot>,
        menu: M,
        cx: &App,
    ) -> impl IntoElement + use<M>
    where
        M: Fn(PopupMenu, &mut Window, &mut App) -> PopupMenu + 'static,
    {
        let label = text(name);
        let muted = cx.theme().muted_foreground;
        let button = button
            .ghost()
            .child(
                h_flex()
                    .gap_2()
                    .child(value.clone())
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
            .accessibility_label(format!("{label}: {value}"))
            .dropdown_menu(move |popup, window, cx| menu(popup, window, cx));
        Self::line(icon, label, button, spot, cx)
    }

    /// The name of a field with its button.
    fn line(
        icon: AppIcon,
        label: SharedString,
        button: impl IntoElement,
        spot: Option<&Spot>,
        cx: &App,
    ) -> gpui_kit::Div {
        let muted = cx.theme().muted_foreground;
        h_flex()
            .min_h(rems(2.75))
            .gap_3()
            .type_row()
            .child(Icon::new(icon).small().text_color(muted))
            .child(div().flex_none().w(rems(6.)).text_color(muted).child(label))
            .child(
                h_flex()
                    .relative()
                    .children(spot.map(note_bounds))
                    .child(button),
            )
    }

    fn tags_field(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let muted = cx.theme().muted_foreground;
        let tags = &data.living_tags(&self.draft.tags);
        let names = if tags.is_empty() {
            text("tag.no_tags")
        } else {
            tag_names(tags, data).into()
        };
        let label = text("tag.title");
        let button = Button::new("new-task-tags")
            .track_focus(&self.tags_focus)
            .ghost()
            .child(
                h_flex()
                    .gap_2()
                    .map(|value| match tag_pills(tags, 2, data, cx) {
                        Some(pills) => value.child(pills),
                        None => value.child(names.clone()),
                    })
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
            .accessibility_label(format!("{label}: {names}"))
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                // The press already closed the list that was open.
                if event.is_keyboard() || !this.closes_tags {
                    this.open_tags(window, cx);
                }
            }));
        Self::line(AppIcon::Tag, label, button, Some(&self.tags_spot), cx).capture_any_mouse_down(
            cx.listener(|this, _, _, _| this.closes_tags = this.tag_picker.is_some()),
        )
    }

    fn open_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = self.tags_spot.get() else {
            return;
        };
        let form = cx.entity().downgrade();
        self.tag_picker = Some(TagPicker::open(
            button.bottom_left() + point(px(0.), px(4.)),
            self.workspace.clone(),
            self.workspace.read(cx).living_tags(&self.draft.tags),
            self.tags_focus.clone(),
            window,
            cx,
            (
                |this: &mut Self| this.tag_picker = None,
                move |tag, is_tagged, _: &mut Window, cx: &mut App| {
                    // An error means the dialog closed.
                    _ = form.update(cx, |form, cx| form.set_tagged(tag, is_tagged, cx));
                },
            ),
        ));
        cx.notify();
    }

    fn set_tagged(&mut self, tag: TagId, is_tagged: bool, cx: &mut Context<Self>) {
        self.draft.tags = self.workspace.read(cx).living_tags(&self.draft.tags);
        self.draft.tags.retain(|other| *other != tag);
        if is_tagged {
            self.draft.tags.push(tag);
        }
        cx.notify();
    }

    /// Only where the project has a template for one task.
    fn template_field(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let data = self.workspace.read(cx);
        if !data.offers(Capability::Templates) {
            return None;
        }
        let templates = data.templates(self.draft.project);
        let singles = templates.filter(|template| template.is_single());
        let singles = singles.map(|it| (Some(it.id), SharedString::from(&it.name)));
        let mut choices: Choices<Option<TemplateId>> = vec![(None, text("template.none"))];
        choices.extend(singles);
        if choices.len() == 1 {
            return None;
        }
        let current = self.draft.template;
        let chosen = choices.iter().find(|(id, _)| *id == current);
        let value = chosen.map_or_default(|(_, name)| name.clone());
        let form = cx.entity().downgrade();
        let menu = move |menu: PopupMenu, _: &mut Window, _: &mut App| {
            let form = form.clone();
            menus::choose(menu, &choices, current, move |template, window, cx| {
                // An error means the dialog closed.
                _ = form.update(cx, |form, cx| form.use_template(template, window, cx));
            })
        };
        let button = Button::new("new-task-template");
        let icon = AppIcon::LayoutTemplate;
        let line = Self::field(button, icon, "template.title", &value, None, menu, cx);
        let muted = cx.theme().muted_foreground;
        let note = current.and_then(|id| included(id, data)).map(|note| {
            // Below the value, past the icon and the name of the field.
            div()
                .pl(rems(9.))
                .pb_2()
                .type_meta()
                .text_color(muted)
                .child(note)
        });
        Some(v_flex().child(line).children(note))
    }

    fn fields(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let has_details = data.offers(Capability::TaskDetails);
        let draft = &self.draft;
        let stage = draft.stage.filter(|stage| data.is_stage_live(*stage));
        let stage = stage.unwrap_or_else(|| data.stage_for(draft.project, draft.status));
        let mut projects: Choices<_> = data
            .projects()
            .into_iter()
            .filter(|project| data.can_work_in(project.id))
            .map(|project| (project.id, (&project.name).into()))
            .collect();
        let is_closed = !data.can_work_in(draft.project);
        if is_closed && let Some(project) = data.project(draft.project) {
            projects.push((project.id, (&project.name).into()));
        }
        v_flex()
            .child(Self::choice(
                "new-task-project",
                AppIcon::FolderKanban,
                "task.project",
                projects,
                draft.project,
                |draft, project| {
                    if draft.project != project {
                        // These belong to the other project.
                        draft.project = project;
                        draft.stage = None;
                        draft.template = None;
                        draft.fields.clear();
                    }
                },
                cx,
            ))
            .children(is_closed.then(|| {
                // Below the value, past the icon and the name of the field.
                div()
                    .id("project-closed")
                    .test_support()
                    .role(Role::Alert)
                    .pl(rems(9.))
                    .pb_2()
                    .type_meta()
                    .text_color(cx.theme().danger)
                    .child(text("project.closed"))
            }))
            .children(self.template_field(cx))
            .map(|fields| {
                if data.is_private(draft.project) {
                    let line = text("private.new_task");
                    let you = div().px_3().child(line);
                    return fields.child(Self::line(
                        AppIcon::Lock,
                        text("task.owner"),
                        you,
                        None,
                        cx,
                    ));
                }
                // As the task will have it, if they do not see this project.
                let owner = if data.sees_project(draft.owner, draft.project) {
                    draft.owner
                } else {
                    data.me()
                };
                fields.child(Self::choice(
                    "new-task-owner",
                    AppIcon::UserRound,
                    "task.owner",
                    menus::people_in(data, draft.project),
                    owner,
                    |draft, owner| draft.owner = owner,
                    cx,
                ))
            })
            .children(self.start_field(cx))
            .child(self.due_field(cx))
            .children(self.repeat_field(cx))
            .child(Self::choice(
                "new-task-status",
                AppIcon::CircleDot,
                "task.status",
                menus::stages(draft.project, data),
                stage,
                |draft, stage| draft.stage = Some(stage),
                cx,
            ))
            .child(Self::choice(
                "new-task-priority",
                AppIcon::Flag,
                "task.priority",
                menus::priorities(),
                draft.priority,
                |draft, priority| draft.priority = priority,
                cx,
            ))
            .children(has_details.then(|| self.tags_field(cx)))
    }
}

impl Render for NewTask {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_missing = self.is_title_missing && self.title.read(cx).value().trim().is_empty();
        v_flex()
            .id("new-task")
            .pt_2()
            .gap_4()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Input::new(&self.title)
                            .large()
                            .aria_label(text("task.title")),
                    )
                    .when(is_missing, |field| {
                        field.child(
                            div()
                                .type_meta()
                                .text_color(cx.theme().danger)
                                .child(text("task.title_missing")),
                        )
                    }),
            )
            .child(Textarea::new(&self.description).aria_label(text("task.description")))
            .child(self.fields(cx))
            .children(self.calendar.as_ref().map(Floating::render))
            .children(self.repeat_menu.as_ref().map(Floating::render))
            .children(self.tag_picker.as_ref().map(Floating::render))
    }
}

/// What a template brings along that the form does not show.
fn included(id: TemplateId, data: &Workspace) -> Option<SharedString> {
    let template = data.template(id)?;
    let count = |count: usize, one, many| (count > 0).then(|| text_count(one, many, count as u64));
    let steps = count(template.steps(), "template.one_step", "template.steps");
    let parts = count(template.parts(), "template.one_part", "template.parts");
    let words: Vec<_> = steps.into_iter().chain(parts).collect();
    (!words.is_empty()).then(|| {
        let words = words.join(", ");
        text_with("template.includes", "what", &words)
    })
}

/// A title made from a message: its first sentence, cut at a word when long.
pub fn title_from(body: &str) -> String {
    const LONGEST: usize = 90;
    let blocks = markup::parse(body);
    let line = blocks[0].text.lines().find(|line| !line.trim().is_empty());
    let line = line.unwrap_or_default().trim();
    let sentence = line.split_inclusive(['.', '?', '!']).next();
    let sentence = sentence.unwrap_or_default().trim_end_matches(['.', '!']);
    let sentence = if sentence.chars().count() < 12 {
        line
    } else {
        sentence
    };
    let mut title = String::new();
    for word in sentence.split_whitespace() {
        if !title.is_empty() && title.chars().count() + word.chars().count() >= LONGEST {
            break;
        }
        if !title.is_empty() {
            title.push(' ');
        }
        title.push_str(word);
    }
    title
}

#[cfg(test)]
mod tests {
    use super::title_from;

    #[test]
    fn a_title_is_the_first_sentence_of_a_message() {
        assert_eq!(
            title_from("Alur gudang masih membingungkan. Bisa dilihat hari ini?"),
            "Alur gudang masih membingungkan"
        );
        assert_eq!(title_from("Oke. Kirim hari ini"), "Oke. Kirim hari ini");
        assert_eq!(
            title_from("  \n Baris kedua dipakai \n"),
            "Baris kedua dipakai"
        );
        assert_eq!(title_from(""), "");
        assert_eq!(
            title_from("- *Cek* label `B-14` di gudang\n- lain"),
            "Cek label B-14 di gudang"
        );
    }

    #[test]
    fn a_long_title_ends_at_a_word() {
        let title = title_from(&"kata ".repeat(60));
        assert!(title.chars().count() <= 90);
        assert!(title.ends_with("kata"));
    }
}
