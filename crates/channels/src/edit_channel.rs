use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window,
    assets::IconName as AppIcon,
    component::{
        Sizable,
        input::{Input, InputState},
        v_flex,
    },
};
use inupm_domain::{ChannelSettings, ConversationId, NameProblem, Posting, Workspace};
use inupm_ui::text;

use crate::fields::{name_field, switch_row};

/// The form with what its managers set about a channel. The caller puts it in
/// a dialog and reads [`EditChannel::settings`] when it is confirmed.
pub struct EditChannel {
    workspace: Entity<Workspace>,
    id: ConversationId,
    name: Entity<InputState>,
    purpose: Entity<InputState>,
    is_private: bool,
    posting: Posting,
    /// Someone tried to go on without a name.
    is_name_missing: bool,
}

impl EditChannel {
    pub fn new(
        workspace: Entity<Workspace>,
        id: ConversationId,
        settings: ChannelSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("channel.name_hint"))
                .default_value(settings.name)
        });
        // What is said about the name depends on the name.
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        let purpose = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("channel.description_hint"))
                .default_value(settings.purpose)
        });
        Self {
            workspace,
            id,
            name,
            purpose,
            is_private: settings.is_private,
            posting: settings.posting,
            is_name_missing: false,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| name.focus(window, cx));
    }

    fn check(&self, cx: &Context<Self>) -> Result<String, NameProblem> {
        let typed = self.name.read(cx).value();
        let data = self.workspace.read(cx);
        data.check_channel_name(&typed, Some(self.id))
    }

    /// What was set. If the name cannot be used, the form says why and the
    /// keyboard returns to it.
    pub fn settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ChannelSettings> {
        let name = self.check(cx);
        self.is_name_missing = name == Err(NameProblem::Missing);
        cx.notify();
        let Ok(name) = name else {
            self.focus(window, cx);
            return None;
        };
        Some(ChannelSettings {
            name,
            purpose: self.purpose.read(cx).value().into(),
            is_private: self.is_private,
            posting: self.posting,
        })
    }
}

impl Render for EditChannel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_managed = self.posting == Posting::Managers;
        let close = cx.listener(|this, is_private: &bool, _, cx| {
            this.is_private = *is_private;
            cx.notify();
        });
        let limit = cx.listener(|this, is_managed: &bool, _, cx| {
            this.posting = if *is_managed {
                Posting::Managers
            } else {
                Posting::Everyone
            };
            cx.notify();
        });
        v_flex()
            .pt_2()
            .gap_5()
            .child(name_field(
                &self.name,
                &self.check(cx),
                self.is_name_missing,
                cx,
            ))
            .child(
                Input::new(&self.purpose)
                    .large()
                    .aria_label(text("channel.description")),
            )
            .child(switch_row(
                "channel-private",
                AppIcon::Lock,
                ("channel.private", "channel.private_hint"),
                self.is_private,
                close,
                cx,
            ))
            .child(switch_row(
                "channel-posting",
                AppIcon::Pencil,
                ("channel.posting", "channel.posting_hint"),
                is_managed,
                limit,
                cx,
            ))
    }
}
