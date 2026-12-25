use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    assets::IconName as AppIcon,
    component::{
        Sizable,
        input::{Input, InputState},
        v_flex,
    },
};
use inupm_domain::{ChannelDraft, NameProblem, Workspace};
use inupm_ui::text;

use crate::{
    PeoplePicker,
    fields::{name_field, switch_row},
};

/// The form for a new channel. The caller puts it in a dialog and reads
/// [`NewChannel::draft`] when it is confirmed.
pub struct NewChannel {
    workspace: Entity<Workspace>,
    name: Entity<InputState>,
    description: Entity<InputState>,
    is_private: bool,
    people: Entity<PeoplePicker>,
    /// Someone tried to go on without a name.
    is_name_missing: bool,
}

impl NewChannel {
    pub fn new(
        workspace: Entity<Workspace>,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("channel.name_hint"))
                .default_value(name)
        });
        // What is said about the name depends on the name.
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        let description =
            cx.new(|cx| InputState::new(window, cx).placeholder(text("channel.description_hint")));
        let people = cx.new(|cx| {
            PeoplePicker::new(
                workspace.clone(),
                Vec::new(),
                "channel.add_people_hint",
                window,
                cx,
            )
            .compact()
        });
        Self {
            workspace,
            name,
            description,
            is_private: false,
            people,
            is_name_missing: false,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| name.focus(window, cx));
    }

    fn check(&self, cx: &Context<Self>) -> Result<String, NameProblem> {
        let typed = self.name.read(cx).value();
        self.workspace.read(cx).check_channel_name(&typed, None)
    }

    /// The finished draft. If the name cannot be used, the form says why and
    /// the keyboard returns to it.
    pub fn draft(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<ChannelDraft> {
        let name = self.check(cx);
        self.is_name_missing = name == Err(NameProblem::Missing);
        cx.notify();
        let Ok(name) = name else {
            self.focus(window, cx);
            return None;
        };
        Some(ChannelDraft {
            name,
            description: self.description.read(cx).value().into(),
            is_private: self.is_private,
            members: self.people.read(cx).picked().to_vec(),
        })
    }
}

impl Render for NewChannel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = cx.listener(|this, is_private: &bool, _, cx| {
            this.is_private = *is_private;
            cx.notify();
        });
        v_flex()
            .pt_2()
            .gap_4()
            .child(name_field(
                &self.name,
                &self.check(cx),
                self.is_name_missing,
                cx,
            ))
            .child(
                Input::new(&self.description)
                    .large()
                    .aria_label(text("channel.description")),
            )
            .child(self.people.clone())
            .child(switch_row(
                "channel-private",
                AppIcon::Lock,
                ("channel.private", "channel.private_hint"),
                self.is_private,
                close,
                cx,
            ))
    }
}
