//! Rules that are nearly finished. Whoever takes one sees it in the form first.

use gpui_kit::{SharedString, assets::IconName as AppIcon};
use inupm_domain::{
    ConversationId, Deed, ProjectId, RuleHome, RulePlan, TaskStatus, Trigger, Weekdays, Workspace,
};
use inupm_ui::text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recipe {
    Blocked,
    Late,
    Welcome,
    Weekly,
}

impl Recipe {
    pub const ALL: [Self; 4] = [Self::Blocked, Self::Late, Self::Welcome, Self::Weekly];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Blocked => "recipe-blocked",
            Self::Late => "recipe-late",
            Self::Welcome => "recipe-welcome",
            Self::Weekly => "recipe-weekly",
        }
    }

    pub const fn icon(self) -> AppIcon {
        match self {
            Self::Blocked => AppIcon::TriangleAlert,
            Self::Late => AppIcon::Hourglass,
            Self::Welcome => AppIcon::Hand,
            Self::Weekly => AppIcon::CalendarDays,
        }
    }

    pub fn name(self) -> SharedString {
        text(match self {
            Self::Blocked => "rule.recipe_blocked",
            Self::Late => "rule.recipe_late",
            Self::Welcome => "rule.recipe_welcome",
            Self::Weekly => "rule.recipe_weekly",
        })
    }

    /// The rule in a place, or in the first one where it fits. `None` if there
    /// is no such place.
    pub fn plan(self, place: Option<RuleHome>, data: &Workspace) -> Option<RulePlan> {
        let (home, trigger, deed) = match self {
            Self::Blocked => {
                let project = project(place, data)?;
                let stage = data.stage_for(project, TaskStatus::Blocked);
                let chat = channel(None, Some(project), data)?;
                let text = text("rule.recipe_blocked_text").to_string();
                (
                    RuleHome::Project(project),
                    Trigger::Status(stage),
                    Deed::Post { chat, text },
                )
            }
            Self::Late => (
                RuleHome::Project(project(place, data)?),
                Trigger::Late,
                Deed::Tell {
                    who: data.me(),
                    text: text("rule.recipe_late_text").to_string(),
                },
            ),
            Self::Welcome => {
                let chat = channel(place, None, data)?;
                let text = text("rule.recipe_welcome_text").to_string();
                (
                    RuleHome::Channel(chat),
                    Trigger::Joined,
                    Deed::Post { chat, text },
                )
            }
            Self::Weekly => {
                let chat = channel(place, None, data)?;
                let text = text("rule.recipe_weekly_text").to_string();
                let trigger = Trigger::Time {
                    days: Weekdays::MONDAY,
                    minute: 9 * 60,
                };
                (RuleHome::Channel(chat), trigger, Deed::Post { chat, text })
            }
        };
        Some(RulePlan {
            name: self.name().as_ref().into(),
            home,
            trigger,
            conditions: Vec::new(),
            deeds: vec![deed],
        })
    }
}

fn project(place: Option<RuleHome>, data: &Workspace) -> Option<ProjectId> {
    let mut projects = data.projects().into_iter().map(|project| project.id);
    let here = match place {
        Some(RuleHome::Project(id)) => Some(id),
        _ => None,
    };
    let is_open = |id: &ProjectId| data.can_make_rules(RuleHome::Project(*id));
    here.filter(is_open).or_else(|| projects.find(is_open))
}

/// The channel of a place, one that belongs to a project, or the first one.
pub fn channel(
    place: Option<RuleHome>,
    project: Option<ProjectId>,
    data: &Workspace,
) -> Option<ConversationId> {
    if let Some(RuleHome::Channel(id)) = place {
        return Some(id);
    }
    let open = || {
        let chats = data.joined_conversations();
        chats.filter(|chat| data.can_make_rules(RuleHome::Channel(chat.id)))
    };
    let own = open().find(|chat| project.is_some() && data.channel_project(chat.id) == project);
    own.or_else(|| open().next()).map(|chat| chat.id)
}
