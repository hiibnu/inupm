//! A rule that somebody else changes while its form is open.

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, TestSupportExt, Window, component::ActiveTheme, div,
};
use inupm_domain::{Deed, Permission, RuleId, RulePlan, RuleProblem, Trigger, Workspace};
use inupm_ui::{TypeScale, text, text_with};

use super::{
    super::{form_parts::complaint, words::person},
    Check, Line, RuleForm, most_letters,
};

/// The rule that a form changes.
pub(super) struct Known {
    pub id: RuleId,
    /// As it was when the form last looked.
    pub seen: RulePlan,
    /// As the fields said it then, apart from what this person changed.
    pub read: RulePlan,
}

/// What becomes of one part of the form.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Turn {
    Stay,
    Take,
    /// Both changed it. What stands in the form stays.
    Clash,
}

impl Turn {
    /// `read` is what the form said before this person changed it, and `mine`
    /// what it says now. The rule went from `seen` to `now`.
    fn of<T: PartialEq + ?Sized>((mine, read): (&T, &T), (seen, now): (&T, &T)) -> Self {
        if seen == now || mine == now {
            Self::Stay
        } else if mine == read {
            Self::Take
        } else {
            Self::Clash
        }
    }
}

/// Why nothing about a rule can be saved any more, while its form is open. What
/// was typed stays there to copy.
pub(super) fn closed(id: Option<RuleId>, data: &Workspace) -> Option<&'static str> {
    match id.map(|id| data.rule(id)) {
        Some(None) => Some("rule.form_gone"),
        Some(Some(rule)) if !data.can_make_rules(rule.plan.home) => Some("rule.form_closed"),
        None if !data.may(Permission::MakeRules) => Some("rule.form_closed"),
        _ => None,
    }
}

impl RuleForm {
    /// Takes over what somebody else changed meanwhile. What this person
    /// changed stays, each part by itself, and the form says so if both did.
    pub(super) fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let data = self.workspace.read(cx);
        if self.problem == Some(RuleProblem::NotAllowed) && data.can_make_rules(self.home) {
            self.problem = None;
        }
        let Some(known) = &self.known else {
            return;
        };
        let now = data.rule(known.id).map(|it| &it.plan);
        let Some(now) = now.filter(|now| **now != known.seen).cloned() else {
            return;
        };
        let Some(mut known) = self.known.take() else {
            return;
        };
        let (seen, read) = (&known.seen, &mut known.read);
        let mut turns = Vec::new();

        let mine = self.name.read(cx).value();
        let turn = Turn::of((&*mine, &*read.name), (&*seen.name, &*now.name));
        if turn == Turn::Take {
            let name = now.name.to_string();
            self.name
                .update(cx, |field, cx| field.set_value(name, window, cx));
            read.name = now.name.clone();
        }
        turns.push(turn);

        let turn = Turn::of((&self.home, &read.home), (&seen.home, &now.home));
        if turn == Turn::Take {
            (self.home, read.home) = (now.home, now.home);
        }
        turns.push(turn);

        let mine = self.read_trigger(cx);
        let was = Some(read.trigger.clone());
        let change = (Some(seen.trigger.clone()), Some(now.trigger.clone()));
        let turn = Turn::of((&mine, &was), (&change.0, &change.1));
        if turn == Turn::Take {
            self.take_trigger(&now.trigger, window, cx);
            read.trigger = self.read_trigger(cx).unwrap_or(now.trigger.clone());
        }
        turns.push(turn);

        let mine = (&self.conditions, &read.conditions);
        let turn = Turn::of(mine, (&seen.conditions, &now.conditions));
        if turn == Turn::Take {
            self.conditions.clone_from(&now.conditions);
            read.conditions.clone_from(&now.conditions);
        }
        turns.push(turn);

        turns.extend(self.follow_deeds((&seen.deeds, &now.deeds), &mut read.deeds, window, cx));

        // One that does not fit what sets it off is not shown, so nobody could
        // take it out.
        let (checks, count) = (self.checks(), self.conditions.len());
        self.conditions.retain(|it| checks.contains(&Check::of(it)));
        let is_less = self.conditions.len() < count;
        self.is_clash |= is_less || turns.contains(&Turn::Clash);
        // It may name a deed by its place.
        self.problem = None;
        known.seen = now;
        self.known = Some(known);
    }

    fn take_trigger(&mut self, now: &Trigger, window: &mut Window, cx: &mut Context<Self>) {
        self.trigger = now.clone();
        self.is_time_wrong = false;
        let (field, words) = match now {
            Trigger::Words(words) => (&self.listens, words.join(", ")),
            Trigger::Time { minute, .. } => (&self.time, super::clock_time(*minute).to_string()),
            _ => return,
        };
        field.update(cx, |field, cx| field.set_value(words, window, cx));
    }

    /// One by one, as long as there are as many everywhere.
    fn follow_deeds(
        &mut self,
        (seen, now): (&[Deed], &[Deed]),
        read: &mut Vec<Deed>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Turn> {
        let mine: Vec<_> = self.lines.iter().map(|line| line.read(cx)).collect();
        let is_alike = [mine.len(), read.len(), seen.len()] == [now.len(); 3];
        if !is_alike {
            let turn = Turn::of((&*mine, &**read), (seen, now));
            if turn == Turn::Take {
                let deeds = now.iter().cloned();
                self.lines = deeds.map(|it| Line::new(it, window, cx)).collect();
                *read = now.to_vec();
            }
            return vec![turn];
        }
        let turns = (0..now.len()).map(|ix| {
            let turn = Turn::of((&mine[ix], &read[ix]), (&seen[ix], &now[ix]));
            if turn == Turn::Take {
                self.lines[ix].take(&now[ix], window, cx);
                read[ix].clone_from(&now[ix]);
            }
            turn
        });
        turns.collect()
    }

    /// What somebody has to know before they save: that it is not possible any
    /// more, that it replaces something, or that the rule changes hands.
    pub(super) fn render_notes(
        &self,
        closed: Option<&'static str>,
        cx: &App,
    ) -> Option<AnyElement> {
        if let Some(words) = closed {
            return Some(complaint(text(words), cx));
        }
        let data = self.workspace.read(cx);
        let rule = self.known.as_ref().and_then(|known| data.rule(known.id))?;
        let is_other = data.is_on_server() && rule.runs_as != data.me();
        let rights = is_other.then(|| {
            let name = person(rule.runs_as, data);
            text_with("rule.will_be_yours", "person", &name)
        });
        let clash = self.is_clash.then(|| text("rule.clash"));
        let notes = [(clash, "rule-clash"), (rights, "rule-rights")];
        let notes = notes.into_iter().filter_map(|(words, id)| {
            Some(
                div()
                    .id(id)
                    .test_support()
                    .role(Role::Status)
                    .aria_label(words.clone()?)
                    .child(words?),
            )
        });
        let notes: Vec<_> = notes.collect();
        (!notes.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .rounded(gpui_kit::rems(1.))
                .bg(cx.theme().muted)
                .type_row()
                .children(notes)
                .into_any_element()
        })
    }
}

impl Line {
    fn take(&mut self, now: &Deed, window: &mut Window, cx: &mut Context<RuleForm>) {
        if now.text().is_some() && most_letters(now) != self.most {
            *self = Self::new(now.clone(), window, cx);
            return;
        }
        self.deed = now.clone();
        let words = now.text().unwrap_or_default().to_owned();
        self.words
            .update(cx, |field, cx| field.set_value(words, window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_both_changed_clashes() {
        // Neither, they, this person, both alike, and both.
        for (mine, now, turn) in [
            ("a", "a", Turn::Stay),
            ("a", "b", Turn::Take),
            ("c", "a", Turn::Stay),
            ("b", "b", Turn::Stay),
            ("c", "b", Turn::Clash),
        ] {
            assert!(
                Turn::of((mine, "a"), ("a", now)) == turn,
                "{mine} and {now}"
            );
        }
    }
}
