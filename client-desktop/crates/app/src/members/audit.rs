//! What people did to run the workspace, in words.

use gpui_kit::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    component::{ActiveTheme, h_flex, v_flex},
    div, rems,
};
use inupm_domain::{AppId, AuditEntry, AuditKind, ConversationId, MemberId, RuleId, Workspace};
use inupm_ui::{Actor, TokenSize, TypeScale, text, text_with_all, when_label};

use super::access_label;
use crate::automation::chat_name;

/// Entries that a page lists. Older ones say little.
const MOST: usize = 100;

pub fn rows(data: &Workspace, most: usize, cx: &App) -> Vec<AnyElement> {
    let entries = data.audit().take(most).enumerate();
    entries
        .filter_map(|(ix, entry)| row(ix, entry, data, cx))
        .collect()
}

pub fn render(data: &Workspace, cx: &App) -> AnyElement {
    let rows = rows(data, MOST, cx);
    let muted = cx.theme().muted_foreground;
    v_flex()
        .id("audit")
        .test_support()
        .gap_1()
        .child(
            div()
                .px_3()
                .pb_2()
                .type_row()
                .text_color(muted)
                .child(text("member.audit_hint")),
        )
        .children(rows)
        .into_any_element()
}

fn row(ix: usize, entry: &AuditEntry, data: &Workspace, cx: &App) -> Option<AnyElement> {
    let by = Actor::of(entry.by, data)?;
    let words = audit_words(entry, data);
    let at = when_label(entry.at, data.now());
    Some(
        h_flex()
            .id(("audit-entry", ix))
            .test_support()
            .aria_label(format!("{words}, {at}"))
            .min_h(rems(3.))
            .px_3()
            .py_1p5()
            .gap_3()
            .child(by.token(TokenSize::Small))
            .child(div().flex_1().min_w_0().type_row().child(words))
            .child(
                div()
                    .flex_none()
                    .type_meta()
                    .tabular()
                    .text_color(cx.theme().muted_foreground)
                    .child(at),
            )
            .into_any_element(),
    )
}

pub fn audit_words(entry: &AuditEntry, data: &Workspace) -> SharedString {
    let by = if entry.by == data.me() {
        text("line.you")
    } else {
        person(entry.by, data)
    };
    let say = |key: &str, more: &[(&str, &str)]| {
        let mut values = vec![("by", &*by)];
        values.extend_from_slice(more);
        text_with_all(key, &values)
    };
    // Whoever may read this knows every place, but not what is in a private
    // channel. A server says itself what the reader may know.
    let rule = |id: RuleId| {
        let is_known = data.is_on_server() || data.may_know_rule(id);
        match data.audited_rule(entry).filter(|_| is_known) {
            Some(name) => name.into(),
            None => text("member.private_rule"),
        }
    };
    match &entry.what {
        AuditKind::Created => say("member.did_create", &[]),
        AuditKind::Access { who, from, to } => {
            let (from, to) = (access_label(*from), access_label(*to));
            let who = person(*who, data);
            say(
                "member.did_access",
                &[("who", &who), ("from", &from), ("to", &to)],
            )
        }
        AuditKind::Deactivated(who) if *who == entry.by => say("member.did_leave", &[]),
        AuditKind::Deactivated(who) => {
            say("member.did_deactivate", &[("who", &person(*who, data))])
        }
        AuditKind::Restored(who) => say("member.did_restore", &[("who", &person(*who, data))]),
        AuditKind::Invited(email, access) => say(
            "member.did_invite",
            &[("email", email), ("role", &access_label(*access))],
        ),
        AuditKind::InviteWithdrawn(email) => say("member.did_withdraw", &[("email", email)]),
        AuditKind::InviteDeclined(email) => say("member.did_decline", &[("email", email)]),
        AuditKind::Joined(who, access) => text_with_all(
            "member.did_join",
            &[
                ("who", &person(*who, data)),
                ("role", &access_label(*access)),
            ],
        ),
        AuditKind::Link(true) => say("member.did_link_on", &[]),
        AuditKind::Link(false) => say("member.did_link_off", &[]),
        AuditKind::LinkRenewed => say("member.did_link_new", &[]),
        AuditKind::RuleMade(id) => say("member.did_rule", &[("name", &rule(*id))]),
        AuditKind::RuleChanged(id) => say("member.did_edit_rule", &[("name", &rule(*id))]),
        AuditKind::RuleSwitched(id, true) => say("member.did_rule_on", &[("name", &rule(*id))]),
        AuditKind::RuleSwitched(id, false) => say("member.did_rule_off", &[("name", &rule(*id))]),
        AuditKind::RuleDeleted(id) => say("member.did_drop_rule", &[("name", &rule(*id))]),
        AuditKind::AppAdded(id) => say("member.did_app", &[("name", &app(*id, data))]),
        AuditKind::AppRemoved(id) => say("member.did_drop_app", &[("name", &app(*id, data))]),
        AuditKind::GithubConnected(chat) => {
            say("member.did_github", &[("place", &place(*chat, data))])
        }
        AuditKind::GithubRenewed(chat) => {
            say("member.did_github_new", &[("place", &place(*chat, data))])
        }
        AuditKind::GithubRemoved(chat) => {
            say("member.did_drop_github", &[("place", &place(*chat, data))])
        }
        AuditKind::SalesAccess(who, is_on) => {
            let key = if *is_on {
                "member.did_sales_on"
            } else {
                "member.did_sales_off"
            };
            say(key, &[("who", &person(*who, data))])
        }
    }
}

fn person(id: MemberId, data: &Workspace) -> SharedString {
    data.member(id)
        .map_or_default(|member| (&member.name).into())
}

fn place(chat: Option<ConversationId>, data: &Workspace) -> SharedString {
    chat.map_or_else(|| text("rule.channel_unseen"), |id| chat_name(id, data))
}

fn app(id: AppId, data: &Workspace) -> SharedString {
    match data.app(id).filter(|app| data.is_visible(app.chat)) {
        Some(app) => (&app.name).into(),
        None => text("member.private_app"),
    }
}

#[cfg(test)]
mod tests {
    use inupm_domain::{AppDraft, Service, mock};

    use super::*;

    #[test]
    fn an_app_in_a_closed_channel_is_not_named() {
        const LAUNCH: ConversationId = ConversationId(1);
        let mut data = mock::workspace();
        let draft = AppDraft {
            service: Service::Webhook,
            name: "Pemantau gaji".into(),
            chat: Some(LAUNCH),
        };
        data.add_app(&draft).expect("complete");
        let words = |data: &Workspace| {
            let entry = data.audit().next().expect("just added").clone();
            audit_words(&entry, data)
        };
        assert!(words(&data).contains("Pemantau gaji"));
        let mut settings = data.channel_settings(LAUNCH).expect("a channel");
        settings.is_private = true;
        data.edit_channel(LAUNCH, &settings).expect("the same name");
        data.leave_chat(LAUNCH).expect("others stay");
        assert!(!words(&data).contains("Pemantau gaji"));
    }
}
