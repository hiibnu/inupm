//! Who a message calls: one person, a team, or everyone in the conversation.

use crate::codec::stored;
use std::{collections::HashSet, ops::Range, sync::Arc};

use crate::{
    ConversationId, ConversationKind, Member, MemberId, NameProblem, Permission, Presence, TeamId,
    Workspace, channels::channel_name,
};

/// What calls everyone in the conversation, in Indonesian and in English.
pub const EVERYONE: [&str; 2] = ["kanal", "channel"];
/// What calls whoever is there at the moment.
pub const WHO_IS_HERE: [&str; 2] = ["sini", "here"];
/// Calling more people than this deserves a second thought.
const HANDFUL: usize = 5;

/// People who are called together under one name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Team {
    pub id: TeamId,
    pub name: Arc<str>,
    pub members: Vec<MemberId>,
    pub(crate) is_deleted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mentioned {
    Member(MemberId),
    Team(TeamId),
    Everyone,
    WhoIsHere,
}

/// What calls more than one person at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MentionGroup {
    Everyone,
    WhoIsHere,
    Team(TeamId),
}

/// The rest of `text` if it starts with a name, whatever its case.
fn after<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = text.chars();
    for wanted in name.chars() {
        let letter = rest.next()?;
        if letter != wanted && !letter.to_lowercase().eq(wanted.to_lowercase()) {
            return None;
        }
    }
    let rest = rest.as_str();
    let goes_on = |rest: &str| rest.starts_with(|it: char| it.is_alphanumeric() || it == '_');
    // "@tim-gudang" does not call "@tim".
    let is_longer = goes_on(rest) || rest.strip_prefix('-').is_some_and(goes_on);
    (!is_longer).then_some(rest)
}

/// What someone is called by, unless someone else has the same one.
pub(crate) fn first_name(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

/// Whether nobody else has the first name of someone.
fn is_only_one<'a, T: PartialEq>(
    who: &T,
    name: &str,
    mut people: impl Iterator<Item = (T, &'a str)>,
) -> bool {
    let wanted = first_name(name).to_lowercase();
    !people.any(|(id, name)| id != *who && first_name(name).to_lowercase() == wanted)
}

/// The names that a text starts with, each with how much text is left after it.
/// A first name that two people share is nobody's.
fn people_at<'a, T: Copy + PartialEq>(
    text: &str,
    people: impl Iterator<Item = (T, &'a str)> + Clone,
) -> impl Iterator<Item = (usize, T)> {
    people.clone().flat_map(move |(id, name)| {
        // Comparing with everyone else waits until the name fits.
        let short = after(text, first_name(name));
        let short = short.filter(|_| is_only_one(&id, name, people.clone()));
        let left = [after(text, name), short].into_iter().flatten();
        left.map(move |rest| (rest.len(), id))
    })
}

/// Everything in a text that `named_at` finds after an `@`, from start to end.
/// It returns how much text is left after a name.
fn called_in<T>(
    text: &str,
    named_at: impl Fn(&str) -> Option<(usize, T)>,
) -> Vec<(Range<usize>, T)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find('@').map(|at| from + at) {
        from = at + 1;
        if text[..at].ends_with(|it: char| it.is_alphanumeric() || it == '_') {
            continue;
        }
        if let Some((rest, who)) = named_at(&text[from..]) {
            from = text.len() - rest;
            found.push((at..from, who));
        }
    }
    found
}

/// Whom a text calls by name, and whether it calls everyone in the
/// conversation. For a server, which knows only names: `people` are all that
/// work in the workspace. Whoever is only called as being there is left out,
/// because following from that would tell when they were.
pub fn called<T: Copy + PartialEq>(text: &str, people: &[(T, &str)]) -> (Vec<T>, bool) {
    let named_at = |text: &str| {
        let named = people_at(text, people.iter().copied());
        let named = named.map(|(rest, id)| (rest, Some(id)));
        let everyone = EVERYONE.into_iter().filter_map(|word| after(text, word));
        // The longest name wins, and among equals the first.
        named
            .chain(everyone.map(|rest| (rest.len(), None)))
            .min_by_key(|(rest, _)| *rest)
    };
    let mut called = Vec::new();
    let mut is_everyone = false;
    for (_, who) in called_in(text, named_at) {
        match who {
            Some(id) if !called.contains(&id) => called.push(id),
            Some(_) => {}
            None => is_everyone = true,
        }
    }
    (called, is_everyone)
}

impl Workspace {
    fn names(&self) -> impl Iterator<Item = (MemberId, &str)> + Clone {
        self.members.iter().map(|it| (it.id, &*it.name))
    }

    /// How a message calls someone: by first name, unless someone else has the
    /// same one.
    pub fn mention_name<'a>(&self, member: &'a Member) -> &'a str {
        if is_only_one(&member.id, &member.name, self.names()) {
            member.first_name()
        } else {
            &member.name
        }
    }

    /// Everything in a text that calls someone, from start to end. A first name
    /// that two people share calls nobody.
    pub fn mentions(&self, text: &str) -> Vec<(Range<usize>, Mentioned)> {
        called_in(text, |text| self.named_at(text))
    }

    /// The longest name that a text starts with, and how much text is left
    /// after it.
    fn named_at(&self, text: &str) -> Option<(usize, Mentioned)> {
        let people = people_at(text, self.names()).min_by_key(|(rest, _)| *rest);
        let mut best = people.map(|(rest, id)| (rest, Mentioned::Member(id)));
        let mut offer = |name: &str, who: Mentioned| {
            if let Some(rest) = after(text, name)
                && best.is_none_or(|(least, _)| rest.len() < least)
            {
                best = Some((rest.len(), who));
            }
        };
        for team in self.teams() {
            offer(&team.name, Mentioned::Team(team.id));
        }
        for word in EVERYONE {
            offer(word, Mentioned::Everyone);
        }
        for word in WHO_IS_HERE {
            offer(word, Mentioned::WhoIsHere);
        }
        best
    }

    /// Whoever a group reaches in a conversation, without the current member.
    /// Someone outside the conversation is never called into it.
    pub fn group_members(&self, chat: ConversationId, group: MentionGroup) -> Vec<MemberId> {
        let Some(chat) = self.conversation(chat) else {
            return Vec::new();
        };
        let team = match group {
            MentionGroup::Team(id) => self.team(id),
            _ => None,
        };
        let is_called = |id: &MemberId| match group {
            MentionGroup::Everyone => true,
            MentionGroup::WhoIsHere => self
                .presence_of(*id)
                .is_some_and(|it| !matches!(it, Presence::Away | Presence::Offline)),
            MentionGroup::Team(_) => team.is_some_and(|team| team.members.contains(id)),
        };
        let members = chat.members.iter().copied();
        members
            .filter(|id| *id != self.me && is_called(id))
            .collect()
    }

    /// The groups that can be called in a conversation. Two people need none.
    pub fn mention_groups(&self, chat: ConversationId) -> Vec<MentionGroup> {
        let kind = self.conversation(chat).map(|chat| chat.kind);
        if !matches!(
            kind,
            Some(ConversationKind::Channel | ConversationKind::Group)
        ) {
            return Vec::new();
        }
        let teams = self.teams().into_iter();
        let teams = teams.map(|team| MentionGroup::Team(team.id));
        let teams = teams.filter(|team| !self.group_members(chat, *team).is_empty());
        let groups = [MentionGroup::Everyone, MentionGroup::WhoIsHere];
        groups.into_iter().chain(teams).collect()
    }

    /// Everyone that the groups in a text reach, if that is more than a
    /// handful.
    pub fn crowd(&self, chat: ConversationId, text: &str) -> Option<usize> {
        let mut called = HashSet::new();
        for (_, who) in self.mentions(text) {
            let group = match who {
                Mentioned::Member(_) => continue,
                Mentioned::Team(id) => MentionGroup::Team(id),
                Mentioned::Everyone => MentionGroup::Everyone,
                Mentioned::WhoIsHere => MentionGroup::WhoIsHere,
            };
            called.extend(self.group_members(chat, group));
        }
        (called.len() > HANDFUL).then_some(called.len())
    }

    /// Whether a text calls the current member, alone, with others, or with one
    /// of their keywords.
    pub fn calls_me(&self, text: &str) -> bool {
        self.has_keyword(text)
            || self.mentions(text).into_iter().any(|(_, who)| match who {
                Mentioned::Member(id) => id == self.me,
                Mentioned::Team(id) => self
                    .team(id)
                    .is_some_and(|team| team.members.contains(&self.me)),
                Mentioned::Everyone | Mentioned::WhoIsHere => true,
            })
    }

    // Teams

    /// Every team, by name.
    pub fn teams(&self) -> Vec<&Team> {
        let mut teams: Vec<_> = self.teams.iter().filter(|it| !it.is_deleted).collect();
        teams.sort_by(|a, b| a.name.cmp(&b.name));
        teams
    }

    pub fn team(&self, id: TeamId) -> Option<&Team> {
        self.teams.iter().find(|it| it.id == id && !it.is_deleted)
    }

    /// The name a team would get. It has to differ from everything else that
    /// can stand after an @.
    pub fn check_team_name(&self, typed: &str, own: Option<TeamId>) -> Result<String, NameProblem> {
        if !self.may(Permission::ManageTeams) {
            return Err(NameProblem::NotAllowed);
        }
        let name = channel_name(typed);
        if name.is_empty() {
            return Err(NameProblem::Missing);
        }
        let mut teams = self.teams.iter().filter(|it| !it.is_deleted);
        let is_same = |other: &str| other.to_lowercase() == name;
        let is_taken = teams.any(|team| Some(team.id) != own && *team.name == *name)
            || EVERYONE.iter().chain(&WHO_IS_HERE).any(|it| *it == name)
            || self.members.iter().any(|it| is_same(it.first_name()));
        if is_taken {
            return Err(NameProblem::Taken);
        }
        Ok(name)
    }

    pub fn create_team(&mut self, name: &str, members: &[MemberId]) -> Result<TeamId, NameProblem> {
        let name = self.check_team_name(name, None)?;
        let id = self.mint_id();
        let id = TeamId(id.unwrap_or_else(|| self.next_keep()));
        self.teams.push(Team {
            id,
            name: name.into(),
            members: self.known(members),
            is_deleted: false,
        });
        Ok(id)
    }

    /// Changes the name and the people of a team. Returns what it was before,
    /// or nothing if that is the same.
    pub fn change_team(
        &mut self,
        id: TeamId,
        name: &str,
        members: &[MemberId],
    ) -> Result<Option<Team>, NameProblem> {
        let name = self.check_team_name(name, Some(id))?;
        let members = self.known(members);
        let mut teams = self.teams.iter_mut();
        let Some(team) = teams.find(|it| it.id == id && !it.is_deleted) else {
            return Ok(None);
        };
        let before = team.clone();
        team.name = name.into();
        team.members = members;
        Ok((*team != before).then_some(before))
    }

    /// Its name stays in old messages and calls nobody.
    pub fn delete_team(&mut self, id: TeamId) -> Option<Team> {
        if !self.may(Permission::ManageTeams) {
            return None;
        }
        let before = self.team(id).cloned()?;
        let team = self.teams.iter_mut().find(|it| it.id == id)?;
        team.is_deleted = true;
        Some(before)
    }

    /// Takes back [`Self::delete_team`] or [`Self::change_team`], unless the
    /// name has a new owner.
    pub fn restore_team(&mut self, before: &Team) -> bool {
        if self.check_team_name(&before.name, Some(before.id)).is_err() {
            return false;
        }
        let team = self.teams.iter_mut().find(|it| it.id == before.id);
        team.is_some_and(|team| {
            *team = before.clone();
            true
        })
    }

    /// Without repeats and strangers.
    fn known(&self, members: &[MemberId]) -> Vec<MemberId> {
        let mut known = Vec::with_capacity(members.len());
        for id in members {
            if self.is_active(*id) && !known.contains(id) {
                known.push(*id);
            }
        }
        known
    }
}

stored! {
    struct Team { id, name, members, is_deleted }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    const LAUNCH: ConversationId = ConversationId(1);
    const RANI: MemberId = MemberId(2);

    fn called(data: &Workspace, text: &str) -> Vec<String> {
        let found = data.mentions(text).into_iter();
        found.map(|(range, _)| text[range].to_owned()).collect()
    }

    /// Two people with the same first name.
    fn namesakes(data: &Workspace) -> (Member, Member) {
        let members = data.members();
        let pairs = members.iter().enumerate().flat_map(|(ix, one)| {
            let rest = members[ix + 1..].iter();
            rest.map(move |other| (one, other))
        });
        let mut pairs = pairs.filter(|(one, other)| one.first_name() == other.first_name());
        let (one, other) = pairs.next().expect("two people with one first name");
        (one.clone(), other.clone())
    }

    #[test]
    fn a_name_is_found_whatever_its_case_and_what_follows() {
        let data = mock::workspace();
        assert_eq!(
            called(&data, "@Rani, @dewi Kartika dan (@SITI)."),
            ["@Rani", "@dewi Kartika", "@SITI"]
        );
        assert_eq!(called(&data, "@Ran @Ranisa rani@Rani @ @Siapa"), [""; 0]);
        assert_eq!(data.mentions("@Rani")[0].1, Mentioned::Member(RANI));
    }

    #[test]
    fn people_with_one_first_name_are_called_by_their_full_name() {
        let data = mock::workspace();
        let (one, other) = namesakes(&data);
        assert_eq!(data.mention_name(&one), &*one.name);
        let first = format!("@{} tolong", one.first_name());
        assert_eq!(data.mentions(&first), []);
        for member in [one, other] {
            let text = format!("@{} tolong", member.name);
            let found = data.mentions(&text);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].1, Mentioned::Member(member.id));
        }
        let rani = data.member(RANI).expect("Rani");
        assert_eq!(data.mention_name(rani), "Rani");
    }

    /// The server only knows names, and must find the same people.
    #[test]
    fn a_server_finds_who_is_called() {
        let data = mock::workspace();
        let people: Vec<_> = data.names().collect();
        let (one, _) = namesakes(&data);
        let shared = format!("@{} @{} @rani", one.first_name(), one.name);
        for text in [
            "@Rani dan @dewi Kartika, @Rani",
            "rani@rani @siapa",
            &shared,
        ] {
            let found = data.mentions(text).into_iter();
            let mut expected: Vec<_> = found.map(|(_, who)| who).collect();
            expected.dedup();
            let (named, is_everyone) = super::called(text, &people);
            let named: Vec<_> = named.into_iter().map(Mentioned::Member).collect();
            expected.truncate(named.len());
            assert_eq!((named, is_everyone), (expected, false), "{text}");
        }
        assert_eq!(super::called("@Kanal, @RANI", &people), (vec![RANI], true));
        // Whoever was there at that moment is nobody's business.
        assert_eq!(super::called("@sini @here", &people), (vec![], false));
    }

    #[test]
    fn a_group_reaches_only_people_in_the_conversation() {
        let mut data = mock::workspace();
        let outsider = MemberId(5);
        let team = data.create_team("Tim Uji", &[RANI, outsider, RANI, data.me()]);
        let team = team.expect("a team");
        assert_eq!(&*data.team(team).expect("it").name, "tim-uji");
        assert_eq!(data.team(team).expect("it").members.len(), 3);
        let reached = data.group_members(LAUNCH, MentionGroup::Team(team));
        assert_eq!(reached, [RANI]);
        let all = data.group_members(LAUNCH, MentionGroup::Everyone);
        let here = data.group_members(LAUNCH, MentionGroup::WhoIsHere);
        assert!(here.len() < all.len() && here.iter().all(|id| all.contains(id)));
        assert!(!all.contains(&data.me()));
        assert!(
            data.mention_groups(LAUNCH)
                .contains(&MentionGroup::Team(team))
        );
        let direct = data.direct_with(RANI).expect("a chat");
        assert_eq!(data.mention_groups(direct), []);
    }

    #[test]
    fn only_a_crowd_needs_a_second_thought() {
        let mut data = mock::workspace();
        data.create_team("berdua", &[RANI, MemberId(3)])
            .expect("a team");
        assert_eq!(data.crowd(LAUNCH, "@berdua @Rani, tolong"), None);
        let everyone = data.group_members(LAUNCH, MentionGroup::Everyone).len();
        for word in ["@kanal", "@channel", "@berdua dan @kanal"] {
            assert_eq!(data.crowd(LAUNCH, word), Some(everyone));
        }
        assert_eq!(data.crowd(LAUNCH, "ke kanal lain"), None);
        assert!(data.calls_me("Halo @sini") && data.calls_me("@Bima") && !data.calls_me("@berdua"));
    }

    #[test]
    fn a_team_name_is_like_no_other_name() {
        let mut data = mock::workspace();
        let id = data.create_team("lapangan", &[RANI]).expect("a team");
        for taken in ["Lapangan", "kanal", "HERE", "rani"] {
            let checked = data.check_team_name(taken, None);
            assert_eq!(checked, Err(NameProblem::Taken), "{taken}");
        }
        assert_eq!(data.check_team_name(" - ", None), Err(NameProblem::Missing));
        assert!(data.check_team_name("lapangan", Some(id)).is_ok());
    }

    #[test]
    fn a_deleted_team_calls_nobody_until_it_returns() {
        let mut data = mock::workspace();
        let id = data.create_team("lapangan", &[RANI]).expect("a team");
        let before = data.change_team(id, "luar", &[RANI, MemberId(3)]);
        let before = before.expect("a free name").expect("a change");
        assert_eq!(data.change_team(id, "luar", &[RANI, MemberId(3)]), Ok(None));
        assert_eq!(called(&data, "@lapangan @luar"), ["@luar"]);

        let deleted = data.delete_team(id).expect("it was there");
        assert!(data.delete_team(id).is_none());
        assert_eq!(called(&data, "@luar"), [""; 0]);
        // The older change is taken back first.
        assert!(data.restore_team(&before));
        assert_eq!(called(&data, "@lapangan"), ["@lapangan"]);
        assert!(data.restore_team(&deleted));
        assert_eq!(called(&data, "@luar"), ["@luar"]);

        data.delete_team(id);
        data.create_team("luar", &[RANI]).expect("the name is free");
        assert!(!data.restore_team(&deleted));
    }
}
