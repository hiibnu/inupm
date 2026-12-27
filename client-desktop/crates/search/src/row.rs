//! The rows of what was found.

use gpui_kit::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    component::{ActiveTheme, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    relative, rems,
};
use inupm_domain::{
    CommentId, ConversationId, GoalId, MessagePath, Moment, Query, TaskId, Workspace,
};
use inupm_ui::{
    Actor, DOC_ROW, TokenSize, TypeScale, date_label, doc_row,
    files::{FILE_ROW, file_row},
    found_text, message_words, moment_label, quarter_label, text_with,
};

use crate::{
    SearchView,
    view::{FoundRow, ROW},
};

impl SearchView {
    pub(crate) fn render_row(&self, row: FoundRow, cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let is_selected = self.selected == Some(row);
        let open = cx.listener(move |this, _, _, cx| this.open(row, cx));
        match row {
            FoundRow::Message(path) => {
                let found = Found::message(path, &self.query, data);
                self.render_found(("found", path.id.0), row, found, cx)
            }
            FoundRow::Comment(task, id) => {
                let found = Found::comment(task, id, &self.query, data);
                self.render_found(("found-comment", id.0), row, found, cx)
            }
            FoundRow::Goal(id) => {
                let found = Found::goal(id, &self.query, data);
                self.render_found(("found-goal", id.0), row, found, cx)
            }
            FoundRow::File(place, id) => data.found_file(place, id).map_or_else(
                || div().h(rems(FILE_ROW)).into_any_element(),
                |found| {
                    file_row(&found, &self.query, is_selected, true, data, cx)
                        .on_click(open)
                        .into_any_element()
                },
            ),
            FoundRow::Doc(id) => data.doc(id).map_or_else(
                || div().h(rems(DOC_ROW)).into_any_element(),
                |doc| {
                    doc_row(doc, &self.query, is_selected, true, data, cx)
                        .on_click(open)
                        .into_any_element()
                },
            ),
        }
    }

    /// A row that says who wrote something and where.
    fn render_found(
        &self,
        id: impl Into<ElementId>,
        row: FoundRow,
        found: Option<Found>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(found) = found else {
            return div().h(rems(ROW)).into_any_element();
        };
        let label = found.label();
        let Found {
            author,
            name,
            place,
            excerpt,
            time,
        } = found;
        let is_selected = self.selected == Some(row);
        let theme = cx.theme();
        let (muted, hover, selection) =
            (theme.muted_foreground, theme.list_hover, theme.list_active);

        h_flex()
            .id(id)
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(label)
            .aria_selected(is_selected)
            .w_full()
            .h(rems(ROW))
            .px_3()
            .gap_3()
            .rounded(rems(0.75))
            .cursor_pointer()
            .map(|row| {
                if is_selected {
                    row.bg(selection)
                } else {
                    row.hover(|style| style.bg(hover))
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| this.open(row, cx)))
            .child(match author {
                Some(author) => author.token(TokenSize::Large).into_any_element(),
                None => div().size(rems(2.75)).into_any_element(),
            })
            .child(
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
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name),
                            )
                            .child(div().min_w_0().truncate().text_color(muted).child(place)),
                    )
                    .child(
                        div()
                            .type_row()
                            .truncate()
                            .child(found_text(excerpt, &self.query, cx)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .type_meta()
                    .tabular()
                    .text_color(muted)
                    .child(time),
            )
            .into_any_element()
    }
}

/// What a result says.
pub(crate) struct Found {
    author: Option<Actor>,
    name: SharedString,
    place: SharedString,
    excerpt: String,
    time: SharedString,
}

impl Found {
    pub fn message(path: MessagePath, query: &Query, data: &Workspace) -> Option<Self> {
        let message = data.known_message(path)?;
        let author = Actor::of(message.author, data);
        let place = place_label(path.chat, data);
        Some(Self {
            name: author.as_ref().map_or_default(Actor::name),
            author,
            place: match path.parent {
                Some(_) => text_with("search.in_thread", "place", &place),
                None => place,
            },
            excerpt: query.excerpt(&message_words(message)),
            time: time_label(message.at, data.now()),
        })
    }

    pub fn comment(task: TaskId, id: CommentId, query: &Query, data: &Workspace) -> Option<Self> {
        let comment = data.known_comment(task, id)?;
        let task = data.task(task)?;
        let author = Actor::of(comment.author, data);
        Some(Self {
            name: author.as_ref().map_or_default(Actor::name),
            author,
            place: format!("{} {}", task.key, task.title).into(),
            excerpt: query.excerpt(&comment.text()),
            time: time_label(comment.at, data.now()),
        })
    }

    /// A goal says its title, and the words that made it fit.
    pub fn goal(id: GoalId, query: &Query, data: &Workspace) -> Option<Self> {
        let goal = data.goal(id)?;
        let owner = data.member(goal.plan.owner);
        let result = goal.plan.results.iter().map(|it| &*it.title);
        let notes = goal.check_ins().map(|it| &*it.note);
        let texts: Vec<&str> = result.chain(notes).collect();
        let fits = texts.iter().find(|text| !query.ranges(text).is_empty());
        let excerpt = fits.or(texts.first()).copied().unwrap_or_default();
        Some(Self {
            author: Actor::of(goal.plan.owner, data),
            name: SharedString::from(&goal.plan.title),
            place: owner.map_or_default(|owner| SharedString::from(&owner.name)),
            excerpt: query.excerpt(excerpt),
            time: quarter_label(goal.plan.quarter),
        })
    }

    pub fn label(&self) -> String {
        let Self {
            name,
            place,
            excerpt,
            time,
            ..
        } = self;
        format!("{name}, {place}, {excerpt}, {time}")
    }
}

pub(crate) fn place_label(place: ConversationId, data: &Workspace) -> SharedString {
    data.conversation(place)
        .map_or_default(|chat| chat.title().into())
}

/// Several results can be from one day, so the time is always there.
fn time_label(at: Moment, now: Moment) -> SharedString {
    let time = moment_label(at);
    if at.day() == now.day() {
        time
    } else {
        format!("{} {time}", date_label(at, now)).into()
    }
}
