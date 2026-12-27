//! Whether a message reached the others, and what can be done if it did not.

use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
    },
    div,
};
use inupm_domain::{
    Connection, Delivery, Message, MessagePath, UploadChoice, UploadProblem, Uploading, Workspace,
};
use inupm_ui::{TypeScale, text, text_count, text_with};

use crate::host::MessageHost;

/// Says that something is on its way, or why it is not.
pub fn sending_line<I: Into<ElementId>>(
    id: I,
    data: &Workspace,
    cx: &App,
) -> impl IntoElement + use<I> {
    let words = text(match data.connection() {
        Connection::Offline => "chat.waits_for_connection",
        Connection::Ended => "chat.not_sent",
        Connection::Online | Connection::Failing => "chat.sending",
    });
    h_flex()
        .id(id)
        .test_support()
        .role(Role::Status)
        .gap_2()
        .type_meta()
        .aria_label(words.clone())
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(AppIcon::Clock).small())
        .child(words)
}

/// Below a message of the current member that is not with the others yet.
pub fn delivery_line<V: MessageHost>(
    message: &Message,
    path: MessagePath,
    data: &Workspace,
    view: &WeakEntity<V>,
    cx: &App,
) -> Option<AnyElement> {
    let line = h_flex()
        .id(("delivery", path.id.0))
        .test_support()
        .gap_2()
        .type_meta();
    if let Some(uploading) = data.uploading(message)
        && message.delivery == Delivery::Sending
    {
        return Some(match &uploading.problem {
            None => progress_line(line, uploading, path, data, view, cx),
            Some((name, problem)) => problem_line(line, name, *problem, path, view, cx),
        });
    }
    if message.delivery == Delivery::Sending {
        return Some(sending_line(("delivery", path.id.0), data, cx).into_any_element());
    }
    if message.delivery != Delivery::Failed || !data.can_write(path.chat) {
        return None;
    }
    let (again, deleting) = (view.clone(), view.clone());
    Some(
        line.flex_wrap()
            .text_color(cx.theme().danger)
            .child(text("chat.failed"))
            .child(
                Button::new(("resend", path.id.0))
                    .outline()
                    .small()
                    .border_color(cx.theme().border)
                    .label(text("chat.resend"))
                    .on_click(move |_, window, cx| {
                        // An error means the view closed.
                        _ = again.update(cx, |host, cx| {
                            host.keep(cx, |data| data.resend(path.chat, path.id));
                            // The button goes away with the failure.
                            host.focus_composer(window, cx);
                        });
                    }),
            )
            .child(
                Button::new(("drop-failed", path.id.0))
                    .ghost()
                    .small()
                    .label(text("chat.drop"))
                    .on_click(move |_, window, cx| {
                        // An error means the view closed.
                        _ = deleting.update(cx, |host, cx| host.delete(path, window, cx));
                    }),
            )
            .into_any_element(),
    )
}

/// One of the things to do about files that are on their way.
fn choice_button<V: MessageHost>(
    choice: UploadChoice,
    path: MessagePath,
    view: &WeakEntity<V>,
    cx: &App,
) -> Button {
    let (id, label) = match choice {
        UploadChoice::Cancel => ("cancel-upload", "chat.upload_cancel"),
        UploadChoice::Again => ("upload-again", "chat.resend"),
        UploadChoice::AsItIs => ("upload-as-it-is", "chat.upload_as_it_is"),
        UploadChoice::Without => ("send-without", "chat.upload_without"),
        UploadChoice::ToDraft => ("upload-to-draft", "chat.upload_to_draft"),
    };
    let button = Button::new((id, path.id.0)).small().label(text(label));
    let button = match choice {
        UploadChoice::Again | UploadChoice::AsItIs => {
            button.outline().border_color(cx.theme().border)
        }
        _ => button.ghost(),
    };
    let view = view.clone();
    button.on_click(move |_, window, cx| {
        // An error means the view closed.
        _ = view.update(cx, |host, cx| {
            host.keep(cx, |data| data.choose_upload(path, choice));
            // The button may go away with the choice.
            host.focus_composer(window, cx);
        });
    })
}

fn progress_line<V: MessageHost>(
    line: impl StatefulInteractiveElement + ParentElement + Styled + IntoElement,
    uploading: &Uploading,
    path: MessagePath,
    data: &Workspace,
    view: &WeakEntity<V>,
    cx: &App,
) -> AnyElement {
    let percent = match uploading.size {
        0 => 100,
        size => uploading.sent.min(size) * 100 / size,
    };
    let words = match data.connection() {
        Connection::Offline => text("chat.upload_waits"),
        Connection::Ended => text("chat.not_sent"),
        Connection::Online | Connection::Failing => {
            text_with("chat.uploading", "percent", &percent.to_string())
        }
    };
    line.aria_label(words.clone())
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(AppIcon::Upload).small())
        .child(div().tabular().child(words))
        .child(choice_button(UploadChoice::Cancel, path, view, cx))
        .into_any_element()
}

fn problem_line<V: MessageHost>(
    line: impl StatefulInteractiveElement + ParentElement + Styled + IntoElement,
    name: &str,
    problem: UploadProblem,
    path: MessagePath,
    view: &WeakEntity<V>,
    cx: &App,
) -> AnyElement {
    use UploadChoice::{Again, AsItIs, Cancel, ToDraft, Without};
    let (words, choices): (_, &[UploadChoice]) = match problem {
        UploadProblem::Changed => ("chat.upload_changed", &[AsItIs, Without, Cancel]),
        UploadProblem::Missing => ("chat.upload_missing", &[Again, Without, Cancel]),
        UploadProblem::NoRoom => ("chat.upload_no_room", &[Again, ToDraft]),
        UploadProblem::Refused => ("chat.upload_refused", &[Again, Without, ToDraft]),
    };
    let words = text_with(words, "name", name);
    let choices = choices.iter();
    line.flex_wrap()
        .aria_label(words.clone())
        .text_color(cx.theme().danger)
        .child(div().min_w_0().child(words))
        .children(choices.map(|choice| choice_button(*choice, path, view, cx)))
        .into_any_element()
}

/// The line above a field while there is no working connection.
pub fn connection_line<V: MessageHost>(
    data: &Workspace,
    cx: &Context<V>,
) -> Option<impl IntoElement + use<V>> {
    let words = match data.connection() {
        Connection::Online => return None,
        Connection::Failing => text("chat.bad_connection"),
        Connection::Ended => text("chat.ended"),
        Connection::Offline => match data.waiting() {
            0 => text("chat.offline"),
            count => text_count("chat.offline_one", "chat.offline_many", count as u64),
        },
    };
    Some(
        h_flex()
            .id("connection-line")
            .test_support()
            .aria_label(words.clone())
            .px_3()
            .pb_2()
            .gap_2()
            .type_meta()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(AppIcon::WifiOff).small())
            .child(div().min_w_0().child(words)),
    )
}
