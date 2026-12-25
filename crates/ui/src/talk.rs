//! Lets the people of a call speak in turn. Nobody here has a voice yet.

use std::time::Duration;

use gpui_kit::{Context, Entity, Subscription, Task};
use inupm_domain::{MemberId, Workspace};

const TURNS: [Duration; 4] = [
    Duration::from_millis(3200),
    Duration::from_millis(2100),
    Duration::from_millis(4300),
    Duration::from_millis(2700),
];

/// Who speaks in the call of the current member. It rests while nobody could
/// see it.
pub struct Talk {
    workspace: Entity<Workspace>,
    speaker: Option<MemberId>,
    is_heard: bool,
    turns: Option<Task<()>>,
    _subscription: Subscription,
}

impl Talk {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |this, _, cx| this.follow(cx));
        Self {
            workspace,
            speaker: None,
            is_heard: false,
            turns: None,
            _subscription: subscription,
        }
    }

    pub fn speaker(&self) -> Option<MemberId> {
        self.speaker
    }

    pub fn set_heard(&mut self, is_heard: bool, cx: &mut Context<Self>) {
        if self.is_heard != is_heard {
            self.is_heard = is_heard;
            self.follow(cx);
        }
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let speakers = self.workspace.read(cx).speakers();
        let has_left = self.speaker.is_some_and(|it| !speakers.contains(&it));
        if !self.is_heard || speakers.is_empty() {
            self.turns = None;
            self.speak(None, cx);
        } else if self.turns.is_none() || has_left {
            self.turns = Some(cx.spawn(async move |this, cx| {
                for turn in 0_usize.. {
                    let passed_on = this.update(cx, |this, cx| {
                        let people = this.workspace.read(cx).speakers();
                        let next = people.get(turn % people.len().max(1)).copied();
                        this.speak(next, cx);
                    });
                    if passed_on.is_err() {
                        return;
                    }
                    let pause = TURNS[turn % TURNS.len()];
                    cx.background_executor().timer(pause).await;
                }
            }));
        }
    }

    fn speak(&mut self, next: Option<MemberId>, cx: &mut Context<Self>) {
        if self.speaker != next {
            self.speaker = next;
            cx.notify();
        }
    }
}
