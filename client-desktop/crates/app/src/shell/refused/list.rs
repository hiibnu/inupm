//! What the server did not take, below each other in one notice, so that each
//! can be read, copied, and put away by itself.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AppContext, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt, WeakEntity, Window,
    component::{
        ActiveTheme, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        notification::Notification,
        scroll::ScrollableElement,
        v_flex,
    },
    div, rems,
};
use inupm_domain::{MessagePath, ScheduledId, sync::Unsent};
use inupm_ui::{copy_words, notice, text};

use crate::{remote::Remote, shell::Shell};

/// In characters. The button copies all of it.
const PREVIEW: usize = 160;

type Title = Rc<dyn Fn() -> SharedString>;

/// What someone can do about it.
#[derive(Clone)]
enum Then {
    Nothing,
    /// The words stay on the disk until they are taken back.
    TakeBack(Vec<Unsent>, Entity<Remote>),
    /// A message that waits and could not go out.
    Again(ScheduledId),
    Show(MessagePath),
}

struct Row {
    id: u64,
    title: Title,
    words: String,
    files: SharedString,
    then: Then,
}

pub(crate) struct Untaken {
    rows: Vec<Row>,
    next: u64,
    shell: WeakEntity<Shell>,
    scroll: ScrollHandle,
}

impl Shell {
    /// The words that stand there now.
    #[cfg(test)]
    pub(crate) fn untaken_words(&self, cx: &App) -> Vec<String> {
        let list = self.live.untaken.as_ref();
        let rows = list.map(|list| list.read(cx).rows.iter());
        let rows = rows.into_iter().flatten();
        rows.map(|row| row.words.clone()).collect()
    }

    /// What is said above them.
    #[cfg(test)]
    pub(crate) fn untaken_titles(&self, cx: &App) -> Vec<SharedString> {
        let list = self.live.untaken.as_ref();
        let rows = list.map(|list| list.read(cx).rows.iter());
        rows.into_iter()
            .flatten()
            .map(|row| (row.title)())
            .collect()
    }

    fn tell_untaken(&mut self, row: Row, window: &mut Window, cx: &mut Context<Self>) {
        let shell = cx.weak_entity();
        let list = self.live.untaken.get_or_insert_with(|| {
            cx.new(|_| Untaken {
                rows: Vec::new(),
                next: 0,
                shell,
                scroll: ScrollHandle::new(),
            })
        });
        let list = list.clone();
        list.update(cx, |list, cx| {
            list.next += 1;
            let id = list.next;
            list.rows.push(Row { id, ..row });
            cx.notify();
        });
        let note = Notification::new()
            .id::<Untaken>()
            .content(move |_, _, _| list.clone().into_any_element())
            // Each row has a button of its own.
            .closable(false)
            .autohide(false);
        window.push_notification(note, cx);
    }

    /// Says what did not happen. Nobody may be looking just then, so it stays.
    pub(in crate::shell) fn tell_not_done(
        &mut self,
        title: impl Fn() -> SharedString + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tell_untaken(Row::new(title, Then::Nothing), window, cx);
    }

    /// Hands words back. They stay until someone decides.
    pub(in crate::shell) fn tell_words(
        &mut self,
        title: impl Fn() -> SharedString + 'static,
        words: Vec<Unsent>,
        remote: &Entity<Remote>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let all = words.iter().map(|it| it.text.as_str());
        let all: Vec<_> = all.filter(|it| !it.is_empty()).collect();
        let files = words.iter().flat_map(|it| &it.files);
        let files: Vec<_> = files.map(|it| it.name.as_str()).collect();
        let row = Row {
            words: all.join("\n\n"),
            files: files.join(", ").into(),
            ..Row::new(title, Then::TakeBack(words, remote.clone()))
        };
        self.tell_untaken(row, window, cx);
    }

    /// The same for words that nothing keeps.
    pub(in crate::shell) fn tell_left(
        &mut self,
        title: impl Fn() -> SharedString + 'static,
        words: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = Row {
            words,
            ..Row::new(title, Then::Nothing)
        };
        self.tell_untaken(row, window, cx);
    }

    pub(in crate::shell) fn tell_not_sent(
        &mut self,
        title: impl Fn() -> SharedString + 'static,
        words: String,
        id: ScheduledId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = Row {
            words,
            ..Row::new(title, Then::Again(id))
        };
        self.tell_untaken(row, window, cx);
    }

    pub(in crate::shell) fn tell_sent_already(
        &mut self,
        path: MessagePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = || text("later.already_sent");
        self.tell_untaken(Row::new(title, Then::Show(path)), window, cx);
    }
}

impl Shell {
    /// What waits got another time, or was deleted on another device.
    pub(in crate::shell) fn forget_settled(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = self.live.untaken.clone() else {
            return;
        };
        let data = self.workspace.read(cx);
        let is_settled = |row: &Row| match row.then {
            Then::Again(id) => data.scheduled(id).is_none_or(|it| it.problem.is_none()),
            _ => false,
        };
        let settled = list.read(cx).rows.iter().filter(|row| is_settled(row));
        let settled: Vec<_> = settled.map(|row| row.id).collect();
        list.update(cx, |list, cx| {
            for id in settled {
                list.put_away(id, window, cx);
            }
        });
    }
}

impl Row {
    fn new(title: impl Fn() -> SharedString + 'static, then: Then) -> Self {
        Self {
            id: 0,
            title: Rc::new(title),
            words: String::new(),
            files: SharedString::default(),
            then,
        }
    }

    fn preview(&self) -> SharedString {
        match self.words.char_indices().nth(PREVIEW) {
            Some((end, _)) => format!("{}…", self.words[..end].trim_end()).into(),
            None => self.words.clone().into(),
        }
    }

    fn has_words(&self) -> bool {
        !(self.words.is_empty() && self.files.is_empty())
    }
}

impl Untaken {
    fn put_away(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.rows.retain(|row| row.id != id);
        if self.rows.is_empty() {
            window.remove_notification::<Self>(cx);
        }
        cx.notify();
    }

    fn button(id: &'static str, label: &str, cx: &App) -> Button {
        Button::new(id)
            .outline()
            .small()
            .border_color(cx.theme().border)
            .label(text(label))
    }

    fn copy(row: &Row, cx: &Context<Self>) -> Button {
        let (id, words) = (row.id, row.words.clone());
        let then = row.then.clone();
        Self::button("copy-refused", "server.copy", cx).on_click(cx.listener(
            move |this, _, window, cx| {
                copy_words(words.clone(), cx);
                // What waits stays in the list of its page.
                if let Then::TakeBack(words, remote) = &then {
                    remote.update(cx, |remote, cx| remote.let_go(words, cx));
                    this.put_away(id, window, cx);
                }
            },
        ))
    }

    fn buttons(&self, row: &Row, cx: &Context<Self>) -> Vec<AnyElement> {
        let id = row.id;
        let shell = self.shell.clone();
        match &row.then {
            Then::Nothing if row.words.is_empty() => Vec::new(),
            Then::TakeBack(words, remote) if !row.files.is_empty() => {
                // A clipboard would hold the words only.
                let (words, remote) = (words.clone(), remote.clone());
                let again = Self::button("write-again", "server.write_again", cx);
                let again = again.on_click(cx.listener(move |this, _, window, cx| {
                    let count = remote.update(cx, |remote, cx| {
                        let back = words.iter().filter(|it| remote.go_on_with(it, cx));
                        back.count()
                    });
                    if count == 0 {
                        let sorry = notice(|| text("server.place_gone")).autohide(true);
                        window.push_notification(sorry, cx);
                    }
                    this.put_away(id, window, cx);
                }));
                vec![again.into_any_element()]
            }
            Then::Nothing | Then::TakeBack(..) => vec![Self::copy(row, cx).into_any_element()],
            Then::Again(waiting) => {
                let waiting = *waiting;
                let later = shell.clone();
                let move_it = Self::button("move-refused", "later.another_time", cx).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.put_away(id, window, cx);
                        let at = window.mouse_position();
                        // An error means the window closed.
                        _ = later.update(cx, |shell, cx| {
                            shell.ask_other_time(waiting, at, window, cx);
                        });
                    }),
                );
                let delete = Self::button("delete-refused", "later.delete", cx).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.put_away(id, window, cx);
                        // An error means the window closed.
                        _ = shell.update(cx, |shell, cx| {
                            shell.mark(cx, |data| data.cancel_scheduled(waiting).is_some());
                        });
                    }),
                );
                let copy = (!row.words.is_empty()).then(|| Self::copy(row, cx));
                let mut all: Vec<_> = copy
                    .into_iter()
                    .map(IntoElement::into_any_element)
                    .collect();
                all.push(move_it.into_any_element());
                all.push(delete.into_any_element());
                all
            }
            Then::Show(path) => {
                let path = *path;
                let show = Self::button("show-sent", "later.show_sent", cx).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.put_away(id, window, cx);
                        // An error means the window closed.
                        _ = shell.update(cx, |shell, cx| shell.go_to_path(path, window, cx));
                    },
                ));
                vec![show.into_any_element()]
            }
        }
    }

    fn render_row(&self, row: &Row, is_first: bool, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let id = row.id;
        let has_words = row.has_words();
        let quote = has_words.then(|| {
            let files = (!row.files.is_empty()).then(|| {
                div()
                    .id("refused-files")
                    .test_support()
                    .line_clamp(3)
                    .text_ellipsis()
                    .child(row.files.clone())
            });
            div()
                .pl_3()
                .border_l_2()
                .border_color(theme.border)
                .text_color(theme.muted_foreground)
                .children((!row.words.is_empty()).then(|| div().child(row.preview())))
                .children(files)
        });
        let buttons = self.buttons(row, cx);
        let close = Button::new("close-refused")
            .ghost()
            .xsmall()
            .icon(IconName::Close)
            .accessibility_label(text("later.dismiss"))
            .on_click(cx.listener(move |this, _, window, cx| this.put_away(id, window, cx)));
        let content = v_flex()
            .id(ElementId::from(("refused", id)))
            .test_support()
            .flex_none()
            .gap_2()
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child((row.title)()))
                    .child(div().flex_none().child(close)),
            )
            .children(quote)
            .children(
                (!buttons.is_empty()).then(|| h_flex().flex_wrap().gap_2().children(buttons)),
            );
        if is_first {
            return content.into_any_element();
        }
        content
            .pt_3()
            .border_t_1()
            .border_color(theme.border)
            .into_any_element()
    }
}

impl Render for Untaken {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows.iter().enumerate();
        let rows: Vec<_> = rows
            .map(|(ix, row)| self.render_row(row, ix == 0, cx))
            .collect();
        div()
            .relative()
            .text_sm()
            .line_height(rems(1.25))
            .child(
                v_flex()
                    .id("refused-rows")
                    .max_h(rems(24.))
                    .gap_3()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
            .vertical_scrollbar(&self.scroll)
    }
}
