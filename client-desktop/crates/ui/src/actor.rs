//! Whoever says or does something: a person, a rule, or an app.

use gpui_kit::{
    App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, assets::IconName as AppIcon,
    component::ActiveTheme,
};
use inupm_domain::{Member, MemberId, Robot, Service, Workspace};

use crate::{IconTile, PersonToken, Reach, Tint, TokenSize, profile::actor_link, text, text_with};

/// The mark of a service. None of them carries the logo of a product.
pub fn service_icon(service: Service) -> AppIcon {
    match service {
        Service::Calendar => AppIcon::CalendarDays,
        Service::Drive => AppIcon::HardDrive,
        Service::Code => AppIcon::GitBranch,
        Service::Webhook => AppIcon::Webhook,
    }
}

/// The colours of everything that is no person.
pub fn robot_tint(cx: &App) -> Tint {
    let theme = cx.theme();
    Tint {
        fill: theme.muted,
        ink: theme.muted_foreground,
    }
}

#[derive(Clone)]
enum Face {
    Person(Box<Member>),
    Robot(AppIcon),
}

#[derive(Clone)]
pub struct Actor {
    id: MemberId,
    name: SharedString,
    face: Face,
}

impl Actor {
    pub fn of(id: MemberId, data: &Workspace) -> Option<Self> {
        let face = match id.robot() {
            None => Face::Person(Box::new(data.member(id)?.clone())),
            Some(Robot::Rule(_)) => Face::Robot(AppIcon::Workflow),
            Some(Robot::App(id)) => Face::Robot(service_icon(data.app(id)?.service)),
        };
        Some(Self {
            id,
            name: data.actor_name(id)?.into(),
            face,
        })
    }

    pub fn name(&self) -> SharedString {
        self.name.clone()
    }

    /// The name for the middle of a line, where a person needs only the first.
    pub fn short_name(&self) -> SharedString {
        match &self.face {
            Face::Person(member) => member.first_name().to_owned().into(),
            Face::Robot(_) => self.name(),
        }
    }

    /// The name in a sentence, which says what a robot is.
    pub fn in_sentence(&self) -> SharedString {
        match self.id.robot() {
            None => self.name(),
            Some(Robot::Rule(_)) => text_with("robot.rule_named", "name", &self.name),
            Some(Robot::App(_)) => text_with("robot.app_named", "name", &self.name),
        }
    }

    /// What stands next to the name of a robot, so nobody takes it for a
    /// person.
    pub fn kind(&self) -> Option<SharedString> {
        self.id.robot().map(|robot| {
            text(match robot {
                Robot::Rule(_) => "robot.rule",
                Robot::App(_) => "robot.app",
            })
        })
    }

    pub fn token(&self, size: TokenSize) -> ActorToken {
        ActorToken {
            face: self.face.clone(),
            size,
        }
    }

    /// Makes something lead to the profile of a person, or to what a robot is.
    pub fn link<I: Into<ElementId>, C: IntoElement>(
        &self,
        id: I,
        reach: Reach,
        child: C,
        cx: &App,
    ) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<I, C> {
        actor_link(id, (self.id, &self.name), reach, child, cx)
    }
}

/// The name of whoever did something, for the middle of a sentence.
pub fn actor_name(id: MemberId, data: &Workspace) -> SharedString {
    Actor::of(id, data).map_or_default(|actor| actor.in_sentence())
}

/// The portrait of a person, or a plain tile.
#[derive(IntoElement)]
pub struct ActorToken {
    face: Face,
    size: TokenSize,
}

impl RenderOnce for ActorToken {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        match self.face {
            Face::Person(member) => PersonToken::new(&member).size(self.size).into_any_element(),
            Face::Robot(icon) => {
                IconTile::new(icon, robot_tint(cx), self.size.rems()).into_any_element()
            }
        }
    }
}
