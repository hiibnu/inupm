//! Emoji, calls to groups, messages for later, threads, and reactions, in the
//! real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, MouseButton, MouseDownEvent,
    PlatformInput, Point, TestAppContext, Window, WindowBounds, WindowOptions,
    component::WindowExt, point, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{
    Access, ConversationId, DraftPlace, Emoji, MemberId, Message, MessageId, MessagePath,
    ReactionKind, ScheduledId, SendPlace, StaffChange, TaskId, Workspace, mock,
};
use inupm_settings::Section;
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const RANI: MemberId = MemberId(2);
const DEWI: MemberId = MemberId(3);

struct TestApp<'a> {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(cx: &'a mut TestAppContext) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| {
            let mut data = mock::workspace();
            // Every draft here is written by the test itself.
            let kept: Vec<_> = data.drafts().map(|draft| draft.place).collect();
            for place in kept {
                data.discard_draft(place);
            }
            data
        });
        let shared = workspace.clone();
        let (window, shell) = cx
            .update(|cx| {
                let bounds = Bounds::new(Point::default(), size(px(1440.), px(900.)));
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..WindowOptions::default()
                };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    cx.new(|cx| Shell::new(shared, window, cx))
                })
            })
            .await
            .expect("open the test window");
        Self {
            window,
            shell,
            workspace,
            cx,
        }
    }

    fn step<R>(&mut self, action: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let result = self
            .cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                action(window, cx)
            })
            .expect("the window stays open");
        self.cx.run_until_parked();
        result
    }

    fn press(&mut self, key: &str) {
        self.step(|window, cx| window.press(key, cx));
    }

    fn input(&mut self, words: &str) {
        self.step(|window, cx| window.input(words, cx));
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.step(|window, cx| window.click(id, cx));
    }

    /// Lets entering elements reach their place.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.step(Window::simulate_next_frame);
            self.cx
                .executor()
                .advance_clock(std::time::Duration::from_millis(250));
            self.cx.run_until_parked();
        }
    }

    fn is_shown(&mut self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        self.step(|window, _| window.try_find(id).is_some())
    }

    fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    fn change<R>(&mut self, change: impl FnOnce(&mut Workspace) -> R) -> R {
        let result = self.workspace.update(self.cx, |data, cx| {
            cx.notify();
            change(data)
        });
        self.cx.run_until_parked();
        result
    }

    /// The text of the field in the conversation on screen.
    fn typed(&mut self) -> String {
        self.shell.read_with(self.cx, |shell, cx| {
            let composer = shell.chat().read(cx).composer().read(cx);
            composer.draft(cx).to_string()
        })
    }

    fn last(&mut self, chat: ConversationId) -> Message {
        self.data(|data| {
            let chat = data.conversation(chat).expect("it exists");
            chat.messages.last().expect("a message").clone()
        })
    }

    /// Opens a page and lets it arrive.
    fn go(&mut self, id: impl Into<ElementId>) {
        self.click(id);
        self.settle();
    }

    fn waiting(&mut self) -> Vec<ScheduledId> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.drafts().expect("the page").read(cx).waiting()
        })
    }

    fn threads(&mut self) -> Vec<(ConversationId, MessageId)> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.threads().expect("the page").read(cx).shown().to_vec()
        })
    }

    /// Whether an answer is open on the page with threads.
    fn is_answering(&mut self) -> bool {
        self.shell.read_with(self.cx, |shell, cx| {
            let threads = shell.threads().expect("the page").read(cx);
            threads.reply_field().is_some()
        })
    }

    fn thread_in_panel(&mut self) -> Option<(ConversationId, MessageId)> {
        self.shell.read_with(self.cx, Shell::shown_thread)
    }

    fn open_settings(&mut self, section: Section) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_settings(Some(section), window, cx);
            });
        });
        self.settle();
    }

    /// Opens a thread with the keyboard in its field.
    fn write_in(&mut self, place: DraftPlace) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_draft(place, window, cx));
        });
        self.settle();
    }

    /// Schedules the words on screen for tomorrow.
    fn send_tomorrow(&mut self, words: &str) -> ScheduledId {
        self.input(words);
        self.go("send-later");
        self.press("down");
        self.press("enter");
        self.settle();
        self.data(|data| {
            let mut waiting = data.all_scheduled().into_iter();
            waiting.find(|it| *it.text == *words).expect("it waits").id
        })
    }
}

// Emoji

#[gpui_kit::test]
async fn a_click_between_the_buttons_keeps_the_field(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.input("Halo satu ");
    app.step(|window, cx| {
        let field = window.find("composer").bounds();
        let press = MouseDownEvent {
            button: MouseButton::Left,
            position: point(field.center().x, field.bottom() - px(24.)),
            click_count: 1,
            ..MouseDownEvent::default()
        };
        window.dispatch_event(PlatformInput::MouseDown(press), cx);
    });
    app.input("dua");
    assert_eq!(app.typed(), "Halo satu dua");
}

#[gpui_kit::test]
async fn an_emoji_is_found_by_name_and_put_into_the_text(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.input("Beres ");
    app.go("emoji-button");
    app.input("roket");
    app.settle();
    app.press("enter");
    app.settle();
    // The panel is gone, and the keyboard is back after the emoji.
    assert!(!app.is_shown("emoji-panel"));
    app.input("!");
    assert_eq!(app.typed(), "Beres \u{1f680}!");

    // English names work as well, and what was used last comes first.
    app.go("emoji-button");
    app.press("enter");
    app.settle();
    assert_eq!(app.typed(), "Beres \u{1f680}!\u{1f680}");
    app.go("emoji-button");
    app.input("rocket");
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("emoji-panel"));
    assert_eq!(app.typed(), "Beres \u{1f680}!\u{1f680}");
}

#[gpui_kit::test]
async fn a_colon_completes_the_name_of_an_emoji(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.input("Sudah :truk_t");
    app.settle();
    app.press("enter");
    app.settle();
    assert_eq!(app.typed().trim_end(), "Sudah :truk_tiba:");
    // A time is not a name.
    app.press(cmd!("a"));
    app.input("Jam 14:30");
    app.settle();
    assert!(!app.is_shown(("suggested-emoji", 0_usize)));
    app.press("enter");
    app.settle();
    assert_eq!(&*app.last(LAUNCH).body, "Jam 14:30");
}

#[gpui_kit::test]
async fn any_emoji_can_be_a_reaction(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.input("Sudah rilis");
    app.press("enter");
    app.settle();
    let id = app.last(LAUNCH).id;
    app.go(("add-reaction", id.0));
    app.go("react-more");
    app.input("roket");
    app.settle();
    app.press("enter");
    app.settle();
    let rocket = ReactionKind::Emoji(Emoji::Plain("\u{1f680}".into()));
    let reactions = app.last(LAUNCH).reactions;
    assert_eq!(reactions.len(), 1);
    assert_eq!(reactions[0].kind, rocket);
    assert!(!app.is_shown("emoji-panel"));
    let chip = format!("reaction-{}-\u{1f680}", id.0);
    app.click(gpui_kit::SharedString::from(chip));
    assert_eq!(app.last(LAUNCH).reactions, []);
}

#[gpui_kit::test]
async fn an_added_emoji_is_deleted_and_returns_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_settings(Section::Emoji);
    let (id, name) = app.data(|data| {
        let emoji = data.custom_emoji()[0];
        (emoji.id, emoji.name.clone())
    });
    app.go(("delete-emoji", id.0));
    assert!(app.data(|data| data.custom_emoji().iter().all(|it| it.name != name)));
    assert!(!app.is_shown(("custom-emoji", id.0)));
    app.go("undo-emoji");
    assert!(app.is_shown(("custom-emoji", id.0)));
}

#[gpui_kit::test]
async fn a_picture_gets_a_name_and_becomes_an_emoji(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_settings(Section::Emoji);
    let bytes = app.data(|data| data.custom_emoji()[0].picture.bytes.clone());
    let folder = std::env::temp_dir().join(format!("inupm-emoji-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let (good, bad) = (folder.join("Kopi Pagi.svg"), folder.join("catatan.svg"));
    std::fs::write(&good, bytes).expect("a picture");
    std::fs::write(&bad, "bukan gambar").expect("a text");

    // A file without a picture gives a reason and no form.
    app.go("choose-picture");
    app.cx.simulate_path_prompt_response(|_| Some(vec![bad]));
    app.settle();
    assert!(!app.is_shown("add-emoji"));
    app.go("choose-picture");
    app.cx.simulate_path_prompt_response(|_| Some(vec![good]));
    app.settle();
    // The name of the file is offered, and Enter adds the emoji.
    app.press("enter");
    app.settle();
    std::fs::remove_dir_all(&folder).expect("remove the folder");
    assert!(!app.is_shown("add-emoji"));
    let is_known = app.data(|data| {
        data.custom_emoji()
            .iter()
            .any(|it| *it.name == *"kopi_pagi")
    });
    assert!(is_known);
}

// Groups

#[gpui_kit::test]
async fn many_people_are_called_only_after_a_second_yes(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let before = app.last(LAUNCH).id;
    app.input("@kanal rilis malam ini");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("crowd-question"));
    assert_eq!(app.last(LAUNCH).id, before);
    // Escape takes the question back and keeps the words.
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("crowd-question"));
    assert_eq!(app.typed(), "@kanal rilis malam ini");
    app.press("enter");
    app.press("enter");
    app.settle();
    assert_eq!(&*app.last(LAUNCH).body, "@kanal rilis malam ini");
    assert_eq!(app.typed(), "");

    // A small team needs no question.
    app.input("@tim-gudang siap?");
    app.press("enter");
    app.settle();
    assert_eq!(&*app.last(LAUNCH).body, "@tim-gudang siap?");
}

#[gpui_kit::test]
async fn people_with_the_same_first_name_stay_apart(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.input("@agus");
    app.settle();
    // Wijaya comes first.
    app.press("down");
    app.press("enter");
    app.input("tolong cek");
    app.press("enter");
    app.settle();
    let body = app.last(LAUNCH).body;
    assert_eq!(&*body, "@Agus Firmansyah tolong cek");
    let called = app.data(|data| data.mentions(&body).len());
    assert_eq!(called, 1);
}

#[gpui_kit::test]
async fn a_team_is_made_changed_deleted_and_returned(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_settings(Section::Teams);
    app.go("new-team");
    // Without a name the form stays.
    app.go("confirm-form");
    assert!(app.is_shown("confirm-form"));
    app.input("Tim Rilis");
    app.go("confirm-form");
    let find = |app: &mut TestApp, name: &str| {
        app.data(|data| {
            let teams = data.teams().into_iter();
            let mut teams = teams.filter(|team| *team.name == *name);
            teams.next().map(|team| team.id)
        })
    };
    let id = find(&mut app, "tim-rilis").expect("a team");
    app.go(("edit-team", id.0));
    app.press(cmd!("a"));
    app.input("peluncuran");
    app.go("confirm-form");
    assert_eq!(find(&mut app, "peluncuran"), Some(id));
    app.go(("delete-team", id.0));
    assert_eq!(find(&mut app, "peluncuran"), None);
    app.go("undo-team");
    assert_eq!(find(&mut app, "peluncuran"), Some(id));
}

// Later

#[gpui_kit::test]
async fn a_message_waits_until_it_is_sent_now(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let before = app.last(LAUNCH).id;
    let id = app.send_tomorrow("Rapat jam sepuluh");
    assert_eq!(app.last(LAUNCH).id, before);
    assert_eq!(app.typed(), "");
    app.go("show-scheduled");
    assert!(app.waiting().contains(&id));
    let steps = app.waiting().iter().position(|it| *it == id);
    for _ in 0..=steps.expect("it is listed") {
        app.press("down");
    }
    app.press(cmd!("enter"));
    app.settle();
    assert_eq!(&*app.last(LAUNCH).body, "Rapat jam sepuluh");
    assert!(!app.waiting().contains(&id));
    app.go("undo-send-now");
    assert_eq!(app.last(LAUNCH).id, before);
    assert!(app.waiting().contains(&id));
}

#[gpui_kit::test]
async fn undo_gives_the_words_back_to_the_field(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.send_tomorrow("Belum yakin");
    app.go("undo-later");
    assert_eq!(app.typed(), "Belum yakin");
    assert!(app.data(|data| data.scheduled(id).is_none()));

    // Someone who writes something new keeps it, and the message waits on.
    app.press(cmd!("a"));
    let id = app.send_tomorrow("Sudah yakin");
    app.input("Hal lain");
    app.go("undo-later");
    assert_eq!(app.typed(), "Hal lain");
    assert!(app.data(|data| data.scheduled(id).is_some()));
}

#[gpui_kit::test]
async fn a_waiting_message_is_edited_moved_and_cancelled(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.send_tomorrow("Halo");
    app.go("drafts");
    app.go(("waiting", id.0));
    app.input(" semua");
    app.go("save-edit");
    assert_eq!(
        &*app.data(|data| data.scheduled(id).expect("it").text.clone()),
        "Halo semua"
    );

    let at = app.data(|data| data.scheduled(id).expect("it").at);
    app.press("d");
    app.settle();
    // One day later, at the same time.
    app.press("right");
    app.press("enter");
    app.settle();
    let moved = app.data(|data| data.scheduled(id).expect("it").at);
    assert_eq!((moved.day(), moved.hour()), (at.day() + 1, at.hour()));
    app.go("undo-move-later");
    assert_eq!(app.data(|data| data.scheduled(id).expect("it").at), at);

    app.press("backspace");
    app.settle();
    assert!(app.data(|data| data.scheduled(id).is_none()));
    app.press(cmd!("z"));
    assert!(app.data(|data| data.scheduled(id).is_some()));
}

#[gpui_kit::test]
async fn a_chosen_time_has_to_come(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let count = app.data(|data| data.all_scheduled().len());
    app.input("Nanti sore");
    app.go("send-later");
    app.press("up");
    app.press("enter");
    app.settle();
    // Back from tomorrow to today, where nine has passed.
    app.press("left");
    app.press("enter");
    app.settle();
    assert_eq!(app.data(|data| data.all_scheduled().len()), count);
    app.press(cmd!("a"));
    app.input("16.30");
    app.press("enter");
    app.settle();
    let (at, now) = app.data(|data| {
        let mut waiting = data.all_scheduled().into_iter();
        let mine = waiting
            .find(|it| &*it.text == "Nanti sore")
            .expect("it waits");
        (mine.at, data.now())
    });
    assert_eq!((at.day(), at.hour(), at.minute()), (now.day(), 16, 30));
    // The keyboard is back in the field.
    app.input("Lanjut");
    assert_eq!(app.typed(), "Lanjut");
}

// Threads

#[gpui_kit::test]
async fn threads_with_news_come_first_and_are_answered_in_place(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("shift-t"));
    app.settle();
    let first = app.threads()[0];
    assert!(app.data(|data| data.unread_replies(first.0, first.1)) > 0);
    app.press("down");
    app.press("r");
    app.settle();
    app.input("Saya cek siang ini");
    app.press("enter");
    app.settle();
    let said = app.data(|data| {
        let message = data.message(first.0, first.1).expect("it");
        message.replies.last().expect("a reply").body.to_string()
    });
    assert_eq!(said, "Saya cek siang ini");
    assert_eq!(app.data(|data| data.unread_replies(first.0, first.1)), 0);
    // It keeps its place while someone is here, and the list has the keyboard.
    assert_eq!(app.threads()[0], first);
    app.press("enter");
    app.settle();
    assert_eq!(app.thread_in_panel(), Some(first));
}

#[gpui_kit::test]
async fn words_left_in_an_answer_stay_as_a_draft(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.go("threads");
    let (chat, parent) = app.threads()[1];
    for key in ["down", "down", "r"] {
        app.press(key);
    }
    app.input("Belum selesai");
    app.press("escape");
    app.settle();
    let draft = DraftPlace::Thread(chat, parent);
    let kept = app.data(|data| data.draft(draft).map(|it| it.text.to_string()));
    assert_eq!(kept.as_deref(), Some("Belum selesai"));
    app.press("up");
    app.press("r");
    app.settle();
    app.input("Yang lain");
    assert_eq!(app.data(|data| data.drafts().count()), 2);
}

#[gpui_kit::test]
async fn threads_are_left_and_followed_again_in_any_order(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.go("threads");
    let all = app.threads();
    assert!(all.len() > 1);
    app.press("down");
    app.press("backspace");
    app.press("backspace");
    app.settle();
    assert_eq!(app.threads(), all[2..]);
    for _ in 0..2 {
        app.press(cmd!("z"));
    }
    app.settle();
    let mut back = app.threads();
    let mut expected = all.clone();
    back.sort_unstable();
    expected.sort_unstable();
    assert_eq!(back, expected);

    // The panel has the same choice.
    app.press("enter");
    app.settle();
    let (chat, parent) = app.thread_in_panel().expect("a thread");
    app.go("follow-thread");
    assert!(!app.data(|data| data.follows(chat, parent)));
    app.go("follow-thread");
    assert!(app.data(|data| data.follows(chat, parent)));
}

#[gpui_kit::test]
async fn an_empty_list_of_threads_takes_every_key(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.change(|data| {
        for thread in data.followed_threads() {
            data.set_followed(thread.chat, thread.parent, false);
        }
    });
    app.go("threads");
    assert_eq!(app.threads(), []);
    for key in [
        "down",
        "up",
        "enter",
        "r",
        "u",
        "backspace",
        cmd!("z"),
        "escape",
    ] {
        app.press(key);
    }
    assert_eq!(app.threads(), []);
}

#[gpui_kit::test]
async fn a_reply_shows_in_the_channel_too(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.input("Siapa bisa bantu?");
    app.press("enter");
    let parent = app.last(LAUNCH).id;
    let place = DraftPlace::Thread(LAUNCH, parent);
    app.write_in(place);
    app.go("also-in-chat");
    app.write_in(place);
    app.input("Saya bisa");
    app.press("enter");
    app.settle();
    let echo = app.last(LAUNCH);
    assert_eq!(&*echo.body, "Saya bisa");
    let origin = echo.said_in.expect("it was said in a thread");
    assert_eq!(origin.parent, Some(parent));
    // The next one stays in the thread.
    app.input("Besok pagi");
    app.press("enter");
    app.settle();
    assert_eq!(app.last(LAUNCH).id, echo.id);
}

#[gpui_kit::test]
async fn escape_closes_only_the_topmost_thing(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.go("threads");
    app.press("down");
    app.press("r");
    app.settle();
    app.go("emoji-button");
    assert!(app.is_shown("emoji-panel"));
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("emoji-panel"));
    assert!(app.is_answering());
    app.input("@agus");
    app.settle();
    app.press("escape");
    assert!(app.is_answering());
    app.press("escape");
    assert!(!app.is_answering());
}

#[gpui_kit::test]
async fn an_answer_can_wait_for_its_time(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.go("threads");
    let (chat, parent) = app.threads()[1];
    for key in ["down", "down", "r"] {
        app.press(key);
    }
    let id = app.send_tomorrow("Sudah siap");
    let place = app.data(|data| data.scheduled(id).expect("it waits").place);
    assert_eq!(place, SendPlace::thread(chat, parent));
    let path = app.change(|data| data.send_scheduled(id)).expect("sent");
    assert_eq!((path.chat, path.parent), (chat, Some(parent)));
}

#[gpui_kit::test]
async fn a_reply_becomes_a_task_or_joins_one(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.input("Siapa bisa bantu?");
    app.press("enter");
    let parent = app.last(LAUNCH).id;
    let reply = app.change(|data| {
        data.reply(LAUNCH, parent, "Rapikan label rak");
        let message = data.message(LAUNCH, parent).expect("it");
        message.replies[0].id
    });
    let place = DraftPlace::Thread(LAUNCH, parent);
    app.write_in(place);
    let path = MessagePath {
        chat: LAUNCH,
        parent: Some(parent),
        id: reply,
    };
    let count = app.data(|data| data.tasks().count());
    let task = TaskId(209);
    // The keyboard goes from the field back to the reply above it.
    let reach = |app: &mut TestApp, key: &str, target: ElementId| {
        for _ in 0..30 {
            app.press("shift-tab");
            app.press(key);
            app.settle();
            if app.is_shown(target.clone()) {
                return;
            }
        }
        panic!("the reply takes no {key}");
    };
    reach(&mut app, "a", ("attach-to", task.0).into());
    app.input("pg209");
    app.settle();
    app.go(("attach-to", task.0));
    let link = |app: &mut TestApp| app.data(|data| data.message_at(path).expect("it").task);
    assert_eq!(link(&mut app), Some(task));
    app.go("undo-attach");
    assert_eq!(link(&mut app), None);
    app.write_in(place);
    reach(&mut app, "k", "create-task".into());
    app.go("create-task");
    assert!(link(&mut app).is_some());
    assert_eq!(app.data(|data| data.tasks().count()), count + 1);
}

#[gpui_kit::test]
async fn reactions_to_my_message_are_one_item_in_the_inbox(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.input("Gudang siap");
    app.press("enter");
    let path = MessagePath::in_chat(LAUNCH, app.last(LAUNCH).id);
    let before = app.data(|data| data.inbox().count());
    app.change(|data| {
        data.react_by(path, &ReactionKind::Agree, RANI);
        data.react_by(path, &ReactionKind::Love, DEWI);
    });
    assert_eq!(app.data(|data| data.inbox().count()), before + 1);
    let id = app.data(|data| {
        let mut items = data.inbox();
        items
            .find(|it| it.source.path() == Some(path))
            .expect("an item")
            .id
    });
    app.go("inbox");
    let label = app.step(|window, _| {
        let row = window.find(("inbox-item", id.0));
        row.label().map(ToOwned::to_owned)
    });
    let label = label.expect("a name");
    assert!(
        label.contains("Dewi Kartika dan 1 orang lain bereaksi"),
        "{label}"
    );
}

/// Makes the current member a guest.
fn become_guest(app: &mut TestApp) -> StaffChange {
    let change = app.workspace.update(app.cx, |data, cx| {
        cx.notify();
        data.set_access(data.me(), Access::Guest)
    });
    app.settle();
    change.expect("another owner")
}

#[gpui_kit::test]
async fn a_guest_changes_no_team_and_no_emoji(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_settings(Section::Teams);
    let team = app.data(|data| data.teams()[0].id);
    app.go(("delete-team", team.0));
    app.open_settings(Section::Emoji);
    let emoji = app.data(|data| data.custom_emoji()[0].id);
    app.go(("delete-emoji", emoji.0));
    let left = app.data(|data| (data.teams().len(), data.custom_emoji().len()));

    let change = become_guest(&mut app);
    // The page that stood open is gone, and so are the ways to it.
    for id in [
        "emoji-manager",
        "team-manager",
        "settings-teams",
        "settings-emoji",
    ] {
        assert!(!app.is_shown(id), "{id}");
    }
    app.open_settings(Section::Teams);
    assert!(!app.is_shown("team-manager") && !app.is_shown("new-team"));
    // Taking the changes back says why it cannot.
    for undo in ["undo-emoji", "undo-team"] {
        let notices = app.step(|window, cx| window.notifications(cx).len());
        app.go(undo);
        assert!(!app.is_shown(undo));
        let now = app.step(|window, cx| window.notifications(cx).len());
        assert_eq!(now, notices, "{undo} is replaced by a reason");
    }
    let now = app.data(|data| (data.teams().len(), data.custom_emoji().len()));
    assert_eq!(now, left);

    app.workspace.update(app.cx, |data, cx| {
        assert!(data.undo_staff_change(&change));
        cx.notify();
    });
    app.settle();
    app.open_settings(Section::Teams);
    assert!(app.is_shown("new-team"));
    app.open_settings(Section::Emoji);
    assert!(app.is_shown("choose-picture"));
}

#[gpui_kit::test]
async fn a_team_form_says_that_the_role_changed(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_settings(Section::Teams);
    app.go("new-team");
    app.input("Tim Rilis");
    become_guest(&mut app);
    let teams = app.data(|data| data.teams().len());
    app.go("confirm-form");
    assert!(app.is_shown("confirm-form"), "what was typed stays");
    assert_eq!(app.data(|data| data.teams().len()), teams);
}
