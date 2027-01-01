//! The same words for rules.

use gpui_kit::SharedString;
use inupm_domain::{RuleHome, Workspace};
use inupm_protocol::{self as wire, Command, limits};
use inupm_ui::{text, text_with};

/// Names what did not happen, if it is about a rule.
pub(super) fn what(command: &Command) -> Option<SharedString> {
    Some(text(match command {
        Command::CreateRule { plan, .. } => {
            return Some(text_with("server.refused_rule", "name", &plan.name));
        }
        Command::ChangeRule { .. } => "server.refused_rule_change",
        Command::SwitchRule { .. } => "server.refused_rule_switch",
        Command::DeleteRule { .. } | Command::RestoreRule { .. } => "server.refused_rule_move",
        _ => return None,
    }))
}

pub(super) fn why_no_more(command: &Command) -> Option<SharedString> {
    let is_one_more = matches!(
        command,
        Command::CreateRule { .. } | Command::RestoreRule { .. }
    );
    is_one_more.then(|| text_with("server.why_rules", "count", &limits::RULES.to_string()))
}

/// Why the server could not do it with what is there now.
pub(super) fn why_not(command: &Command) -> Option<SharedString> {
    Some(text(match command {
        Command::CreateRule { .. } | Command::ChangeRule { .. } => "server.why_rule_parts",
        Command::SwitchRule { .. } | Command::DeleteRule { .. } | Command::RestoreRule { .. } => {
            "server.why_rule"
        }
        _ => return None,
    }))
}

/// Says so if the place of the rule was put away.
pub(super) fn archived_place(command: &Command, data: &Workspace) -> Option<&'static str> {
    let home = match command {
        Command::CreateRule { plan, .. } | Command::ChangeRule { plan, .. } => match plan.home {
            wire::RuleHome::Channel { conversation } => RuleHome::Channel(conversation.into()),
            wire::RuleHome::Project { project } => RuleHome::Project(project.into()),
            wire::RuleHome::Unknown => return None,
        },
        Command::SwitchRule { rule, .. } | Command::DeleteRule { rule } => {
            data.rule((*rule).into())?.plan.home
        }
        _ => return None,
    };
    match home {
        RuleHome::Channel(id) => {
            let chat = data.conversation(id).filter(|it| it.is_archived);
            chat.map(|_| "channel.is_archived")
        }
        RuleHome::Project(id) => {
            let project = data.project(id).filter(|it| it.is_archived);
            project.map(|_| "project.is_archived")
        }
    }
}

#[cfg(test)]
mod tests {
    use inupm_protocol::{RefusalReason, RulePlan};

    use super::super::{what, why};
    use super::*;

    #[test]
    fn a_refused_rule_says_what_and_why() {
        let rule = 9_u64.try_into().expect("an ID");
        let plan = || RulePlan {
            name: "Kabar stok".into(),
            home: wire::RuleHome::Channel {
                conversation: 1_u64.try_into().expect("an ID"),
            },
            trigger: wire::RuleTrigger::Joined,
            conditions: Vec::new(),
            deeds: Vec::new(),
        };
        let create = Command::CreateRule {
            id: rule,
            plan: plan(),
        };
        assert!(what(Some(&create)).contains("Kabar stok"));
        let restore = Command::RestoreRule { rule };
        for command in [&create, &restore] {
            let full = why(Some(command), RefusalReason::Full, false);
            assert!(full.contains(&limits::RULES.to_string()), "{full}");
        }
        for command in [
            create,
            restore,
            Command::ChangeRule { rule, plan: plan() },
            Command::SwitchRule { rule, is_on: true },
            Command::DeleteRule { rule },
        ] {
            let words = what(Some(&command));
            assert_ne!(words, text("server.refused_change"));
            let gone = why(Some(&command), RefusalReason::Unavailable, false);
            assert_ne!(gone, text("server.why_unavailable"));
            for words in [words, gone] {
                assert!(!words.starts_with("server."), "{words}");
            }
        }
    }
}
