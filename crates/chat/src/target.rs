use std::time::Duration;

use gpui_kit::{Context, Task};
use inupm_domain::MessageId;

/// Long enough to notice after looking away from the place of the click.
const SHOWN: Duration = Duration::from_secs(3);

/// The message someone was just taken to. Its outline goes away by itself.
pub struct Target {
    message: MessageId,
    _end: Task<()>,
}

impl Target {
    pub fn new<V: 'static>(
        message: MessageId,
        cx: &mut Context<V>,
        clear: impl FnOnce(&mut V) + 'static,
    ) -> Self {
        let end = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(SHOWN).await;
            // An error means the view closed.
            _ = view.update(cx, |view, cx| {
                clear(view);
                cx.notify();
            });
        });
        Self { message, _end: end }
    }

    pub fn message(&self) -> MessageId {
        self.message
    }
}
