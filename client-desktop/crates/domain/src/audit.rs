//! What people did to run the workspace, for everyone who shares that work.

use crate::codec::stored;
use std::sync::Arc;

use crate::{Access, AppId, MemberId, Moment, RuleId, Workspace};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditEntry {
    pub by: MemberId,
    pub at: Moment,
    pub what: AuditKind,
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
}

impl Workspace {
    /// Everything on record, the newest first. Taking something back is an
    /// entry of its own.
    pub fn audit(&self) -> impl Iterator<Item = &AuditEntry> {
        self.audit.iter().rev()
    }

    pub(crate) fn note_audit(&mut self, what: AuditKind) {
        self.audit.push(AuditEntry {
            by: self.me,
            at: self.now(),
            what,
        });
    }
}

stored! {
    struct AuditEntry { by, at, what }
}

stored! {
    enum AuditKind {
        Created, Access { who, from, to }, Deactivated(it), Restored(it), Invited(one, two),
        InviteWithdrawn(it), Link(it), LinkRenewed, RuleMade(it), RuleChanged(it),
        RuleSwitched(one, two), RuleDeleted(it), AppAdded(it), AppRemoved(it),
        InviteDeclined(it), Joined(one, two),
    }
}
