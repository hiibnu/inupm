//! What a row of the inbox says and how it looks.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AnyElement, App, FontWeight, Hsla, IntoElement, ParentElement, Pixels, Point, SharedString,
    Styled,
    assets::IconName as AppIcon,
    canvas,
    component::{
        ActiveTheme, Icon,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
    relative, rems,
};
use inupm_domain::{
    ApprovalId, Arrival, CommentId, Conversation, ConversationKind, InboxGroup, InboxReason,
    InboxSource, MemberId, Moment, RunId, TaskId, Workspace, markup::one_line,
};
use inupm_ui::{
    Actor, IconTile, StatusGlyph, Tint, TokenSize, TypeScale, app_tokens, doc_title,
    goal_status_label, message_words, text, text_count, text_with, text_with_all, when_label,
};

/// What a row says, from left to right and top to bottom.
#[derive(Clone)]
pub struct RowWords {
    pub name: SharedString,
    pub event: SharedString,
    pub preview: SharedString,
    /// How much else the row stands for.
    pub more: Option<SharedString>,
}

impl RowWords {
    pub fn of(row: &InboxGroup, data: &Workspace) -> Self {
        let more = row.items.len() as u64 - 1;
        Self {
            more: (more > 0).then(|| text_count("inbox.one_other", "inbox.others", more)),
            ..Self::about(
                row.lead.reason,
                (row.lead.source, Some(row.lead.at)),
                row.lead.from,
                data,
            )
        }
    }

    /// What a notice says about something new.
    pub fn of_arrival(news: &Arrival, data: &Workspace) -> Self {
        if let Some(reason) = news.reason {
            let mut items = data.inbox();
            let item = items.find(|it| (it.source, it.from) == (news.source, news.from));
            let source = (news.source, item.map(|it| it.at));
            return Self::about(reason, source, news.from, data);
        }
        let path = news.source.path();
        let chat = path.and_then(|path| data.conversation(path.chat));
        let place = chat.filter(|chat| !matches!(chat.kind, ConversationKind::Direct(_)));
        let message = path.and_then(|path| data.message_at(path));
        Self {
            name: Actor::of(news.from, data).map_or_default(|from| from.name()),
            event: place.map_or_default(|it| text_with("notify.wrote_in", "place", &it.title())),
            preview: message.map_or_default(|it| one_line(&message_words(it)).into()),
            more: None,
        }
    }

    /// `at` is when the item was made, as far as it is known.
    fn about(
        reason: InboxReason,
        (source, at): (InboxSource, Option<Moment>),
        from: MemberId,
        data: &Workspace,
    ) -> Self {
        let name = match reason {
            InboxReason::Due => text("inbox.due"),
            InboxReason::Overdue => text("inbox.overdue"),
            _ => {
                let from = Actor::of(from, data);
                let name = from.map_or_default(|it| it.name());
                with_others(name, reason, source, data)
            }
        };
        let (event, preview) = describe(reason, (source, at), from, data);
        Self {
            name,
            event,
            preview,
            more: None,
        }
    }
}

/// Whoever caused an item, or a calendar where only a date did.
pub fn face(reason: Option<InboxReason>, from: MemberId, data: &Workspace, cx: &App) -> AnyElement {
    if reason.is_some_and(InboxReason::is_date) {
        let ink = if reason == Some(InboxReason::Overdue) {
            cx.theme().danger
        } else {
            cx.theme().link
        };
        let fill = ink.opacity(0.12);
        let icon = Icon::new(AppIcon::CalendarDays);
        return IconTile::new(icon, Tint { fill, ink }, 2.75).into_any_element();
    }
    match Actor::of(from, data) {
        Some(actor) => actor.token(TokenSize::Large).into_any_element(),
        None => IconTile::new(Icon::new(AppIcon::Inbox), app_tokens(cx).pastel(1), 2.75)
            .into_any_element(),
    }
}

/// The two lines of a row: who did what where, and the text it is about.
pub fn summary(
    words: RowWords,
    status: Option<StatusGlyph>,
    is_unread: bool,
    muted: Hsla,
) -> impl IntoElement {
    let RowWords {
        name,
        event,
        preview,
        more,
    } = words;
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            h_flex()
                .gap(rems(0.375))
                .type_row()
                .child(
                    div()
                        .flex_none()
                        .max_w(relative(0.6))
                        .truncate()
                        .when(is_unread, |name| name.font_weight(FontWeight::SEMIBOLD))
                        .child(name),
                )
                .child(div().min_w_0().truncate().text_color(muted).child(event)),
        )
        .child(
            h_flex()
                .gap_2()
                .children(status)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .type_row()
                        .when(!is_unread, |preview| preview.text_color(muted))
                        .child(preview),
                )
                .children(more.map(|more| {
                    div()
                        .flex_none()
                        .type_meta()
                        .tabular()
                        .text_color(muted)
                        .child(more)
                })),
        )
}

/// What happened, and the text it is about.
fn describe(
    reason: InboxReason,
    (source, at): (InboxSource, Option<Moment>),
    from: MemberId,
    data: &Workspace,
) -> (SharedString, SharedString) {
    match source {
        InboxSource::Message { .. } if reason == InboxReason::MissedCall => {
            (text("inbox.called"), text("inbox.missed"))
        }
        InboxSource::Message { chat, .. } => {
            let key = match reason {
                InboxReason::Reply => "inbox.replied",
                InboxReason::Reaction => "inbox.reacted",
                _ => "inbox.mentioned",
            };
            let place = data.conversation(chat).map_or_default(Conversation::title);
            let body = source.path().and_then(|path| data.message_at(path));
            (
                text_with(key, "place", &place),
                body.map_or_default(|message| one_line(&message_words(message)).into()),
            )
        }
        InboxSource::Approval(id) => describe_approval(reason, from, id, data),
        InboxSource::Run(_, id) => describe_run(id, data),
        InboxSource::Task(id) => {
            let task = data.task(id);
            let project = task.and_then(|task| data.project(task.project));
            let place = project.map_or("", |project| &project.name);
            let key = if reason.is_date() {
                "inbox.at_place"
            } else {
                "inbox.assigned"
            };
            (
                text_with(key, "place", place),
                task.map_or_default(|task| format!("{}  {}", task.key, task.title).into()),
            )
        }
        InboxSource::Comment(task, comment) => describe_comment(reason, task, comment, data),
        InboxSource::CheckIn(id, check_in) => {
            let goal = data.goal(id);
            let title = goal.map_or("", |goal| &goal.plan.title);
            let said = goal.and_then(|goal| goal.check_ins().find(|it| it.id == check_in));
            let words = said.map_or_default(|said| match one_line(&said.note) {
                note if note.is_empty() => goal_status_label(Some(said.status)),
                note => note.into(),
            });
            (text_with("inbox.checked_in", "goal", title), words)
        }
        InboxSource::DocComment(id, comment) => {
            let doc = data.doc(id);
            let title = doc.map_or_default(|doc| doc_title(doc.title()));
            let last = || {
                let said = doc?.comment(comment)?;
                let last = said.answers.last();
                Some(last.map_or(&said.body, |it| &it.body).clone())
            };
            // Others may have answered since, who are not named in the row.
            let words = at.map_or_else(last, |at| data.doc_words(id, comment, (from, at)));
            let key = match reason {
                InboxReason::Mention => "inbox.mentioned",
                InboxReason::Reply => "inbox.replied",
                _ => "inbox.commented",
            };
            let words = words.map_or_default(|it| one_line(&it).into());
            (text_with(key, "place", &title), words)
        }
    }
}

/// What a rule told, and what it was about.
fn describe_run(id: RunId, data: &Workspace) -> (SharedString, SharedString) {
    let news = data.told_by_rule(id);
    let words = news.map_or_default(|it| one_line(&it.text).into());
    (text("inbox.told"), words)
}

fn describe_approval(
    reason: InboxReason,
    from: MemberId,
    id: ApprovalId,
    data: &Workspace,
) -> (SharedString, SharedString) {
    let approval = data.approval(id);
    let answers = approval.map_or_default(|it| &*it.approvers);
    let answer = answers.iter().find(|it| it.member == from);
    let answer = answer.and_then(|it| it.answer.as_ref());
    let key = match (reason, answer) {
        (InboxReason::Answered, Some(answer)) if answer.is_yes => "inbox.approved",
        (InboxReason::Answered, Some(_)) => "inbox.declined",
        // A request that is older than what a server brings.
        (InboxReason::Answered, None) => "inbox.answered",
        _ => "inbox.asks",
    };
    let title = approval.map_or_default(|it| (&it.title).into());
    (text(key), title)
}

fn describe_comment(
    reason: InboxReason,
    task: TaskId,
    comment: CommentId,
    data: &Workspace,
) -> (SharedString, SharedString) {
    let task = data.task(task);
    let key = match reason {
        InboxReason::Mention => "inbox.mentioned",
        InboxReason::Reply => "inbox.replied",
        InboxReason::Reaction => "inbox.reacted_comment",
        _ => "inbox.commented",
    };
    let place = task.map_or("", |task| &task.key);
    let comment = task.and_then(|task| task.answered(comment));
    let words = comment.map_or_default(|it| one_line(&it.text()).into());
    (text_with(key, "place", place), words)
}

/// The time today, otherwise the day.
pub fn time_label(at: Moment, now: Moment) -> SharedString {
    when_label(at, now)
}

/// Everyone whose reaction the item stands for.
fn with_others(
    name: SharedString,
    reason: InboxReason,
    source: InboxSource,
    data: &Workspace,
) -> SharedString {
    if reason != InboxReason::Reaction {
        return name;
    }
    let count = match source {
        InboxSource::Comment(task, id) => {
            let comment = data.task(task).and_then(|task| task.answered(id));
            let reactions = comment.map_or_default(|it| &*it.reactions);
            let mut people: Vec<_> = reactions.iter().flat_map(|it| &it.by).collect();
            people.retain(|by| **by != data.me());
            people.sort_unstable();
            people.dedup();
            people.len()
        }
        source => source.path().map_or(0, |path| data.reactors(path).len()),
    };
    match count.saturating_sub(1) {
        0 => name,
        1 => text_with("inbox.and_one", "name", &name),
        others => text_with_all(
            "inbox.and_more",
            &[("name", &name), ("count", &others.to_string())],
        ),
    }
}

/// A small command at the end of a row. The keyboard uses the shortcut, so
/// Tab does not stop at every row.
pub fn row_action(id: (&'static str, u64), icon: Icon, label: &str, key: &str) -> Button {
    let label = text(label);
    Button::new(id)
        .ghost()
        .icon(icon)
        .tab_stop(false)
        .accessibility_label(label.clone())
        .tooltip(format!("{label} ({key})"))
}

/// Remembers where a menu opens that the keyboard asks for in a row.
pub fn note_corner(corner: &Rc<Cell<Point<Pixels>>>) -> impl IntoElement + use<> {
    let corner = corner.clone();
    canvas(
        move |bounds, window, _| {
            let mut at = bounds.bottom_right();
            at.x -= window.rem_size() * 12.;
            corner.set(at);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use inupm_domain::{GoalStatus, Quarter, mock};
    use inupm_ui::goal_status_label;

    use super::*;

    #[test]
    fn a_missed_call_says_so() {
        let mut data = mock::workspace();
        let caller = MemberId(2);
        let id = data.ring_by(caller).expect("a call");
        assert!(data.stop_ringing(id));
        let rows = data.inbox_rows(|it| it.reason == InboxReason::MissedCall);
        let words = RowWords::of(&rows[0], &data);
        let name = Actor::of(caller, &data).map_or_default(|it| it.name());
        assert_eq!(words.name, name);
        assert_eq!(
            (words.event, words.preview),
            (text("inbox.called"), text("inbox.missed"))
        );
    }

    #[test]
    fn a_check_in_without_a_note_says_how_it_goes() {
        let mut data = mock::workspace();
        let quarter = Quarter::of(data.now());
        let id = data.goals(quarter).next().expect("a goal").id;
        for (note, wanted) in [
            ("Pelan", "Pelan".into()),
            ("", goal_status_label(Some(GoalStatus::Behind))),
        ] {
            data.check_in(id, GoalStatus::Behind, note, &[]);
            let news = data.goal(id).expect("it").check_ins().next();
            let source = InboxSource::CheckIn(id, news.expect("news").id);
            let words = describe(InboxReason::CheckIn, (source, None), data.me(), &data);
            assert_eq!(words.1, wanted);
        }
    }
}
