//! The application in a test window.

use std::time::Duration;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Point, TestAppContext, Window,
    WindowBounds, WindowOptions, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{Conversation, ConversationId, Workspace, mock};

pub struct TestApp<'a> {
    pub window: AnyWindowHandle,
    pub shell: Entity<Shell>,
    pub workspace: Entity<Workspace>,
    pub cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    pub async fn open(cx: &'a mut TestAppContext) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| mock::workspace());
        let shared = workspace.clone();
        let (window, shell) = cx
            .update(|cx| {
                let bounds = Bounds::new(Point::default(), size(px(1440.), px(1100.)));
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

    pub fn step<R>(&mut self, action: impl FnOnce(&mut Window, &mut App) -> R) -> R {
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

    pub fn press(&mut self, key: &str) {
        self.step(|window, cx| window.press(key, cx));
    }

    pub fn input(&mut self, words: &str) {
        self.step(|window, cx| window.input(words, cx));
    }

    pub fn click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.step(|window, cx| window.click(id, cx));
        self.settle();
    }

    /// Lets entering elements reach their place.
    pub fn settle(&mut self) {
        for _ in 0..4 {
            self.step(Window::simulate_next_frame);
            self.cx.executor().advance_clock(Duration::from_millis(250));
            self.cx.run_until_parked();
        }
    }

    pub fn is_shown(&mut self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        self.step(|window, _| window.try_find(id).is_some())
    }

    pub fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    pub fn chat<R>(&mut self, id: ConversationId, read: impl FnOnce(&Conversation) -> R) -> R {
        self.data(|data| read(data.conversation(id).expect("the conversation exists")))
    }

    pub fn visit(&mut self, id: ConversationId) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_conversation(id, window, cx));
        });
        self.settle();
    }

    /// Types a message and sends it, which works only if the keyboard is in
    /// the composer.
    pub fn send(&mut self, words: &str) {
        self.input(words);
        self.press("enter");
    }

    pub fn last_message(&mut self, id: ConversationId) -> String {
        self.chat(id, |chat| {
            let last = chat.messages.iter().rfind(|message| message.is_said());
            last.map_or_default(|message| message.body.to_string())
        })
    }

    /// Takes the entry of the open menu that is `entry` usable ones down.
    pub fn pick(&mut self, entry: usize) {
        for _ in 0..entry {
            self.press("down");
        }
        self.press("enter");
        self.settle();
    }

    pub fn open_menu(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.step(|window, cx| window.right_click(id, cx));
        self.settle();
    }
}
