//! Who came, who left, and what the people who run the workspace did before
//! today.

use super::{ME, TODAY};
use crate::{
    Access, AuditEntry, AuditKind, Contact, ConversationId, Hair, InviteDraft, Look, Member,
    MemberId, Moment, Presence, Workspace, Zone,
};

const LESTARI: MemberId = MemberId(9);
const KEVIN: MemberId = MemberId(12);
const NADIA: MemberId = MemberId(11);
const WULAN: MemberId = MemberId(17);

pub(super) fn set_staff(data: &mut Workspace) {
    data.former_members.push(Member {
        id: WULAN,
        name: "Wulan Sari".into(),
        role: "Admin gudang".into(),
        access: Access::Member,
        presence: Presence::Offline,
        status: None,
        quiet_until: None,
        is_quiet: false,
        away: Vec::new(),
        sees_sales: false,
        leave_quota: None,
        look: Look {
            skin: 1,
            hair: Hair::Bob,
            hair_color: 1,
            outfit: 5,
            glasses: false,
        },
        photo: None,
        contact: Contact {
            team: "Gudang Cikarang".into(),
            phone: "".into(),
            email: "wulan.sari@arunika.example".into(),
            zone: Zone::Western,
        },
    });
    let day = |days: u32, hour, minute| Moment::new(TODAY - days, hour, minute);
    let entry = AuditEntry::new;
    data.audit = vec![
        entry(
            KEVIN,
            day(24, 9, 40),
            AuditKind::Access {
                who: NADIA,
                from: Access::Member,
                to: Access::Guest,
            },
        ),
        entry(LESTARI, day(17, 17, 5), AuditKind::Deactivated(WULAN)),
        entry(ME, day(9, 11, 20), AuditKind::LinkRenewed),
    ];
    for (days, by, email, access, chat) in [
        (
            6,
            LESTARI,
            "tegar.prakoso@arunika.example",
            Access::Member,
            None,
        ),
        (
            1,
            ME,
            "sekar@studiokemasan.example",
            Access::Guest,
            Some(ConversationId(3)),
        ),
    ] {
        let draft = InviteDraft {
            emails: email.into(),
            access,
            chat,
        };
        // Both addresses are complete and new.
        _ = data.invite(&draft);
        let at = day(days, 14, 10);
        if let (Some(invite), Some(entry)) = (data.invites.last_mut(), data.audit.last_mut()) {
            (invite.by, invite.at) = (by, at);
            (entry.by, entry.at) = (by, at);
        }
    }
}
