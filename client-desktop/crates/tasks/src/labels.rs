//! What groups, filters, rhythms, and the fields of a project are called.

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, SharedString, Styled,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, h_flex},
    div, rems,
};
use inupm_domain::{
    DueFilter, Field, FieldKind, FieldTest, FieldValue, Group, Grouping, Horizon, Priority, Repeat,
    Sort, StatusFilter, Weekdays, Workspace,
};
use inupm_ui::{
    PersonToken, StatusGlyph, TokenSize, TypeScale, date_label, decimal_mark, priority_label,
    stage_label, status_label, text, text_with,
};

use crate::{menus::midday, tags::pastel_pill};

pub(crate) fn sort_label(sort: Sort) -> SharedString {
    text(match sort {
        Sort::Manual => "task.sort_manual",
        Sort::Due => "task.due",
        Sort::Priority => "task.priority",
    })
}

pub(crate) fn grouping_label(grouping: Grouping) -> SharedString {
    text(match grouping {
        Grouping::Status => "task.status",
        Grouping::Owner => "task.owner",
        Grouping::Priority => "task.priority",
        Grouping::Tag => "tag.title",
        Grouping::Due => "task.due",
    })
}

pub(crate) fn group_label(group: Group, data: &Workspace) -> SharedString {
    match group {
        Group::Stage(id) => data.stage(id).map_or_default(stage_label),
        Group::Status(kind) => status_label(kind),
        Group::Owner(id) => data
            .member(id)
            .map_or_default(|member| (&member.name).into()),
        Group::Priority(priority) => priority_label(priority),
        Group::Tag(None) => text("tag.no_tags"),
        Group::Tag(Some(id)) => data.tag(id).map_or_default(|tag| (&tag.name).into()),
        Group::Due(horizon) => text(match horizon {
            Horizon::Late => "task.group_late",
            Horizon::Today => "date.today",
            Horizon::ThisWeek => "task.group_week",
            Horizon::Later => "task.group_later",
            Horizon::NoDate => "task.no_due",
            Horizon::Done => "status.done",
        }),
    }
}

/// Tells the headings of a page apart, whatever they are about.
pub(crate) fn group_key(group: Group, data: &Workspace) -> u64 {
    // The low bits say what the group is about.
    let own = |id: u64, about: u64| 1000 + id * 4 + about;
    match group {
        Group::Status(kind) => kind as u64,
        Group::Stage(id) => match data.stage(id) {
            Some(stage) if stage.is_standard() => stage.kind as u64,
            _ => own(id.0, 0),
        },
        Group::Due(horizon) => 10 + horizon as u64,
        Group::Priority(priority) => 20 + priority as u64,
        Group::Owner(id) => own(id.0, 1),
        Group::Tag(id) => id.map_or(30, |id| own(id.0, 2)),
    }
}

/// The picture in front of the name of a group.
pub(crate) fn group_face(group: Group, data: &Workspace, cx: &App) -> Option<AnyElement> {
    let mark = |icon| {
        let muted = cx.theme().muted_foreground;
        Icon::new(icon).small().text_color(muted).into_any_element()
    };
    match group {
        Group::Stage(id) => {
            let stage = data.stage(id)?;
            Some(StatusGlyph::stage(stage).into_any_element())
        }
        Group::Status(kind) => Some(StatusGlyph::new(kind).into_any_element()),
        Group::Owner(id) => {
            let face = PersonToken::new(data.member(id)?).size(TokenSize::Small);
            Some(face.into_any_element())
        }
        Group::Priority(Priority::Normal) | Group::Due(_) => None,
        Group::Priority(Priority::High) => Some(mark(AppIcon::ChevronUp)),
        Group::Priority(Priority::Urgent) => Some(mark(AppIcon::ChevronsUp)),
        Group::Tag(_) => Some(mark(AppIcon::Tag)),
    }
}

/// Such as "Setiap minggu" or "Setiap Sen, Kam".
pub fn repeat_label(repeat: Repeat) -> SharedString {
    match repeat {
        Repeat::Daily => text("repeat.daily"),
        Repeat::WorkDays => text("repeat.work_days"),
        Repeat::Weekly => text("repeat.weekly"),
        Repeat::Fortnightly => text("repeat.fortnightly"),
        Repeat::Monthly(day) => text_with("repeat.monthly", "day", &day.to_string()),
        Repeat::On(days) => text_with("repeat.on", "days", &weekday_names(days)),
    }
}

/// Such as "Sen, Kam".
pub fn weekday_names(days: Weekdays) -> String {
    let names = days.iter().map(|day| text(&format!("date.weekday_{day}")));
    names.collect::<Vec<_>>().join(", ")
}

pub(crate) fn status_filter_label(status: StatusFilter, data: &Workspace) -> SharedString {
    match status {
        StatusFilter::Open => text("filter.open"),
        StatusFilter::Unblocked => text("filter.unblocked"),
        StatusFilter::Kind(kind) => status_label(kind),
        StatusFilter::Stage(id) => data.stage(id).map_or_default(stage_label),
    }
}

pub(crate) fn due_filter_label(due: DueFilter) -> SharedString {
    text(match due {
        DueFilter::Late => "task.group_late",
        DueFilter::Today => "date.today",
        DueFilter::ThisWeek => "task.group_week",
        DueFilter::NoDate => "task.no_due",
    })
}

pub(crate) fn field_test_label(field: &Field, test: &FieldTest, data: &Workspace) -> SharedString {
    match (test, field.kind) {
        (FieldTest::Is(value), _) => field_value_label(field, value, data),
        (FieldTest::Empty, FieldKind::Checkbox) => text("field.unchecked"),
        (FieldTest::Filled, _) => text("filter.filled"),
        (FieldTest::Empty, _) => text("filter.empty"),
    }
}

pub fn field_kind_label(kind: FieldKind) -> SharedString {
    text(match kind {
        FieldKind::Text => "field.text",
        FieldKind::Number => "field.number",
        FieldKind::Choice => "field.choice",
        FieldKind::Date => "field.date",
        FieldKind::Person => "field.person",
        FieldKind::Checkbox => "field.checkbox",
    })
}

pub fn field_icon(kind: FieldKind) -> AppIcon {
    match kind {
        FieldKind::Text => AppIcon::Type,
        FieldKind::Number => AppIcon::Hash,
        FieldKind::Choice => AppIcon::List,
        FieldKind::Date => AppIcon::Calendar,
        FieldKind::Person => AppIcon::UserRound,
        FieldKind::Checkbox => AppIcon::SquareCheck,
    }
}

/// What a task says in a field, in words.
pub fn field_value_label(field: &Field, value: &FieldValue, data: &Workspace) -> SharedString {
    match value {
        FieldValue::Choice(id) => field
            .option(*id)
            .map_or_default(|option| (&option.name).into()),
        _ => value_label(value, data),
    }
}

/// The same without the field, which only a choice needs.
pub(crate) fn value_label(value: &FieldValue, data: &Workspace) -> SharedString {
    match value {
        FieldValue::Text(words) => words.into(),
        FieldValue::Number(amount) => amount.label(decimal_mark()).into(),
        FieldValue::Choice(_) => SharedString::default(),
        FieldValue::Date(day) => date_label(midday(*day), data.now()),
        FieldValue::Person(id) => data
            .member(*id)
            .map_or_default(|member| (&member.name).into()),
        FieldValue::Checked => text("field.checked"),
    }
}

/// The same as it looks on a card or in a row.
pub fn field_mark(field: &Field, value: &FieldValue, data: &Workspace, cx: &App) -> AnyElement {
    let label = field_value_label(field, value, data);
    let option = match value {
        FieldValue::Choice(id) => field.option(*id),
        _ => None,
    };
    if let Some(option) = option {
        return pastel_pill(label, option.color, cx).into_any_element();
    }
    let muted = cx.theme().muted_foreground;
    match value {
        FieldValue::Person(id) => {
            h_flex()
                .min_w_0()
                .gap_1()
                .children(data.member(*id).map(|member| {
                    PersonToken::new(member)
                        .size(TokenSize::Small)
                        .into_any_element()
                }))
                .child(div().min_w_0().truncate().type_meta().child(
                    data.member(*id).map_or_default(|member| {
                        SharedString::from(member.first_name().to_owned())
                    }),
                ))
                .into_any_element()
        }
        FieldValue::Checked => Icon::new(AppIcon::SquareCheck)
            .small()
            .text_color(muted)
            .into_any_element(),
        _ => div()
            .min_w_0()
            .max_w(rems(9.))
            .truncate()
            .type_meta()
            .tabular()
            .child(label)
            .into_any_element(),
    }
}
