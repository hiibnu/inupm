//! What people did to run the workspace, for everyone who shares that work.

use crate::codec::stored;
use std::sync::Arc;

use inupm_protocol::{self as wire, AuditId, Capability};

use crate::{Access, AppId, ConversationId, MemberId, Moment, Permission, RuleId, Workspace};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditEntry {
    pub by: MemberId,
    pub at: Moment,
    pub what: AuditKind,
    /// What a server says that the rule was called then. Ask
    /// [`Workspace::audited_rule`].
    pub(crate) rule: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuditKind {
    Created,
    Access {
        who: MemberId,
        from: Access,
        to: Access,
    },
    Deactivated(MemberId),
    Restored(MemberId),
    Invited(Arc<str>, Access),
    InviteWithdrawn(Arc<str>),
    /// Whoever was asked turned it down. It is on record for whoever sent it.
    InviteDeclined(Arc<str>),
    /// Someone accepted an invitation.
    Joined(MemberId, Access),
    /// Whether the link for new members works from now on.
    Link(bool),
    LinkRenewed,
    RuleMade(RuleId),
    RuleChanged(RuleId),
    RuleSwitched(RuleId, bool),
    RuleDeleted(RuleId),
    AppAdded(AppId),
    AppRemoved(AppId),
    /// To a channel, unless it is out of sight.
    GithubConnected(Option<ConversationId>),
    GithubRenewed(Option<ConversationId>),
    GithubRemoved(Option<ConversationId>),
    /// Whether someone sees the deals from now on.
    SalesAccess(MemberId, bool),
}

/// The part of the audit of a server that was asked for, the newest first. It
/// is never in a file, because it names people who were only invited.
#[derive(Clone, Debug, Default)]
pub(crate) struct AuditSheet {
    entries: Vec<(AuditId, AuditEntry)>,
    /// The last one of the server, also if this version cannot show it.
    last: Option<AuditId>,
    has_older: bool,
}

impl AuditEntry {
    pub(crate) const fn new(by: MemberId, at: Moment, what: AuditKind) -> Self {
        Self {
            by,
            at,
            what,
            rule: None,
        }
    }

    /// Nothing for one that this version cannot tell.
    fn of(it: &wire::AuditEntry, utc_offset: i64) -> Option<Self> {
        use wire::Audited;
        let by = it.by.into();
        let rule = match &it.what {
            Audited::RuleMade { name, .. }
            | Audited::RuleChanged { name, .. }
            | Audited::RuleSwitched { name, .. }
            | Audited::RuleDeleted { name, .. } => name.as_deref().map(Into::into),
            _ => None,
        };
        let what = match &it.what {
            Audited::Created => AuditKind::Created,
            Audited::Access { member, from, to } => AuditKind::Access {
                who: (*member).into(),
                from: (*from).into(),
                to: (*to).into(),
            },
            Audited::Deactivated { member } => AuditKind::Deactivated((*member).into()),
            Audited::Restored { member } => AuditKind::Restored((*member).into()),
            Audited::Invited { email, access } => {
                AuditKind::Invited(email.as_str().into(), (*access).into())
            }
            Audited::InviteWithdrawn { email } => AuditKind::InviteWithdrawn(email.as_str().into()),
            Audited::InviteDeclined { email } => AuditKind::InviteDeclined(email.as_str().into()),
            Audited::Joined { access } => AuditKind::Joined(by, (*access).into()),
            Audited::Link { is_on } => AuditKind::Link(*is_on),
            Audited::LinkRenewed => AuditKind::LinkRenewed,
            Audited::RuleMade { rule, .. } => AuditKind::RuleMade((*rule).into()),
            Audited::RuleChanged { rule, .. } => AuditKind::RuleChanged((*rule).into()),
            Audited::RuleSwitched { rule, is_on, .. } => {
                AuditKind::RuleSwitched((*rule).into(), *is_on)
            }
            Audited::RuleDeleted { rule, .. } => AuditKind::RuleDeleted((*rule).into()),
            Audited::GithubConnected { channel } => {
                AuditKind::GithubConnected(channel.map(Into::into))
            }
            Audited::GithubRenewed { channel } => AuditKind::GithubRenewed(channel.map(Into::into)),
            Audited::GithubRemoved { channel } => AuditKind::GithubRemoved(channel.map(Into::into)),
            Audited::SalesAccess { member, is_on } => {
                AuditKind::SalesAccess((*member).into(), *is_on)
            }
            Audited::Unknown => return None,
        };
        Some(Self {
            by,
            at: Moment::of(it.at, utc_offset),
            what,
            rule,
        })
    }
}

impl Workspace {
    /// Everything on record, the newest first. Taking something back is an
    /// entry of its own. On a server it is what [`Self::take_audit`] took in.
    pub fn audit(&self) -> impl Iterator<Item = &AuditEntry> {
        let (own, told): (&[AuditEntry], &[_]) = if !self.is_on_server() {
            (&self.audit, &[])
        } else if self.can_see_audit() {
            (&[], &self.windows.audit.entries)
        } else {
            (&[], &[])
        };
        own.iter().rev().chain(told.iter().map(|it: &(_, _)| &it.1))
    }

    /// Whether the current member may read the audit, and there is one.
    pub fn can_see_audit(&self) -> bool {
        self.offers(Capability::Audit) && self.access().may(Permission::ManageMembers)
    }

    /// What to ask a server for to get the entries after those that are here,
    /// with [`inupm_protocol::audit`]. Nothing if there are no more, or if not
    /// even the first came.
    pub fn older_audit(&self) -> Option<AuditId> {
        let sheet = &self.windows.audit;
        sheet.last.filter(|_| sheet.has_older)
    }

    /// Takes in what a server answered. `before` is what it was asked for. The
    /// newest entries go on top of those that are here, if nothing is missing in
    /// between, and take their place otherwise.
    pub fn take_audit(&mut self, before: Option<AuditId>, page: &wire::AuditPage) {
        if !self.can_see_audit() {
            self.windows.audit = AuditSheet::default();
            return;
        }
        let offset = self.utc_offset;
        let entries = page.entries.iter();
        let came = entries.filter_map(|it| Some((it.id, AuditEntry::of(it, offset)?)));
        let last = page.entries.last().map(|it| it.id);
        let sheet = &mut self.windows.audit;
        if before.is_some() {
            // An answer that came twice, or after the beginning changed.
            if before == sheet.last {
                sheet.entries.extend(came);
                sheet.last = last.or(sheet.last);
                sheet.has_older = page.has_older;
            }
            return;
        }
        let known = std::mem::take(sheet);
        sheet.entries = came.collect();
        (sheet.last, sheet.has_older) = (last, page.has_older);
        // The server counts them up.
        if let Some(from) = last.filter(|from| known.last.is_some_and(|it| it < *from))
            && known.entries.first().is_some_and(|it| it.0 >= from)
        {
            let older = known.entries.into_iter().filter(|it| it.0 < from);
            sheet.entries.extend(older);
            (sheet.last, sheet.has_older) = (known.last, known.has_older);
        }
    }

    /// What a rule in an entry is called, or was called then. Nothing if the
    /// current member may not know.
    pub fn audited_rule<'a>(&'a self, entry: &'a AuditEntry) -> Option<&'a Arc<str>> {
        let (AuditKind::RuleMade(id)
        | AuditKind::RuleChanged(id)
        | AuditKind::RuleSwitched(id, _)
        | AuditKind::RuleDeleted(id)) = entry.what
        else {
            return None;
        };
        let own = || self.rule_name(id).filter(|_| !self.is_on_server());
        entry.rule.as_ref().or_else(own)
    }

    /// A server notes it itself.
    pub(crate) fn note_audit(&mut self, what: AuditKind) {
        if self.is_on_server() {
            return;
        }
        let entry = AuditEntry::new(self.me, self.now(), what);
        self.audit.push(entry);
    }
}

stored! {
    struct AuditEntry { by, at, what, rule }
}

stored! {
    enum AuditKind {
        Created, Access { who, from, to }, Deactivated(it), Restored(it), Invited(one, two),
        InviteWithdrawn(it), Link(it), LinkRenewed, RuleMade(it), RuleChanged(it),
        RuleSwitched(one, two), RuleDeleted(it), AppAdded(it), AppRemoved(it),
        InviteDeclined(it), Joined(one, two), GithubConnected(it), GithubRenewed(it),
        GithubRemoved(it), SalesAccess(one, two),
    }
}
