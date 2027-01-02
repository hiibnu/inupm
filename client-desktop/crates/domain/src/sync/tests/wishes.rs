//! What only the server decides: it is asked, and the screen waits for it.

use inupm_protocol::{self as wire, Command, Outcome, ProfileField, Refusal, RefusalReason};

use super::{BUDI, Client, DEWI, RANI, Server, company};
use crate::{Access, Capability, MemberId, WorkspaceId};

const RANI_HERE: MemberId = MemberId(RANI);
const DEWI_HERE: MemberId = MemberId(DEWI);

fn owner() -> (Server, Client) {
    let (server, mut rani, _) = company();
    rani.replica.capabilities = Capability::STEP_2.to_vec();
    rani.notice();
    (server, rani)
}

fn answer(client: &mut Client, outcome: Outcome) {
    let batch = client.replica.next_batch().expect("it waits").clone();
    let answer = wire::Answer {
        id: batch.id,
        epoch: client.replica.epoch.expect("known"),
        outcome,
        replaced: Vec::new(),
        replaced_tags: Vec::new(),
        replaced_sections: Vec::new(),
        seq: client.replica.cursor,
    };
    let step = client.replica.answer(&mut client.root, &answer);
    client.refused.extend(step.expect("it fits").refused);
}

#[test]
fn a_role_changes_once_the_server_says_so() {
    let (_, mut rani) = owner();
    let change = rani.act(|it| it.set_access(DEWI_HERE, Access::Admin));
    let change = change.expect("an owner may");
    assert!(change.is_asked() && change.can_undo());
    assert_eq!(rani.root.access_of(DEWI_HERE), Access::Member);
    assert!(rani.root.waits_for(DEWI_HERE) && !rani.root.waits_for(MemberId(BUDI)));
    let again = rani.act(|it| it.set_access(DEWI_HERE, Access::Guest));
    assert!(again.is_none(), "one question at a time");
    assert!(!rani.root.can_deactivate(DEWI_HERE));

    assert!(rani.act(|it| it.undo_staff_change(&change)));
    let [
        Command::SetAccess { only_if: None, .. },
        Command::SetAccess { to, only_if, .. },
    ] = &rani.waiting()[..]
    else {
        panic!("{:?}", rani.waiting());
    };
    assert_eq!(
        (*to, *only_if),
        (wire::Access::Member, Some(wire::Access::Admin))
    );
}

#[test]
fn a_refusal_leaves_everyone_as_they_were() {
    let (_, mut rani) = owner();
    let change = rani.act(|it| it.deactivate(DEWI_HERE)).expect("it asks");
    assert!(!change.can_undo() && rani.root.is_active(DEWI_HERE));
    assert!(rani.act(|it| it.deactivate(RANI_HERE)).is_none());
    rani.save();
    // It survives the end of the application.
    let bytes = rani.replica.to_bytes().expect("a file");
    let mut read = crate::sync::Replica::read(&bytes).expect("good");
    assert!(rani.root.open_shared(&read) && read.attach(&mut rani.root, [7; 16]));
    assert!(rani.root.waits_for(DEWI_HERE));
    rani.replica = read;
    let refused = Refusal {
        command: 0,
        reason: RefusalReason::Unavailable,
    };
    answer(&mut rani, Outcome::Refused(refused));
    assert!(rani.root.is_active(DEWI_HERE) && !rani.root.waits_for(DEWI_HERE));
    assert!(rani.refused[0].is_worth_telling());
}

#[test]
fn names_show_at_once_and_only_a_change_is_sent() {
    let (_, mut rani) = owner();
    assert!(rani.act(|it| it.set_my_name(" Rani  Wulandari ")));
    assert!(rani.act(|it| it.set_my_name("Rani Wulandari")));
    assert!(!rani.act(|it| it.set_my_name("  ")));
    rani.act(|it| it.set_my_role("Gudang"));
    assert_eq!(rani.act(|it| it.rename("Toko Melati")), Ok(()));
    assert!(rani.act(|it| it.rename(&"a".repeat(33))).is_err());
    let me = rani.root.member(RANI_HERE).expect("me");
    assert_eq!((&*me.name, &*me.role), ("Rani Wulandari", "Gudang"));
    assert_eq!(&**rani.root.name(), "Toko Melati");
    let [
        Command::ChangeProfile {
            to: ProfileField::Name { .. },
        },
        Command::ChangeProfile {
            to: ProfileField::Job { .. },
        },
        Command::RenameWorkspace { .. },
    ] = &rani.waiting()[..]
    else {
        panic!("{:?}", rani.waiting());
    };
}

#[test]
fn leave_rules_show_at_once_and_only_managers_set_them() {
    let (_, mut rani) = owner();
    assert!(!rani.root.can_set_leave_rules(), "an older server");
    rani.replica.capabilities.push(Capability::LeaveRules);
    rani.notice();
    let first = rani.root.now().day() + 40;
    for (day, name) in [
        (first + 1, "Kedua"),
        (first, " Nyepi "),
        (first, "Hari raya"),
    ] {
        assert_eq!(rani.act(|it| it.set_holiday(day, name)), Ok(true));
    }
    assert!(rani.act(|it| it.set_holiday(first, " ")).is_err());
    assert!(rani.act(|it| it.remove_holiday(first + 1)));
    assert!(!rani.act(|it| it.remove_holiday(first + 1)));
    let names = |it: &crate::Workspace| {
        let holidays = it.holidays().iter();
        holidays.map(|it| it.name.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(names(&rani.root), ["Hari raya"]);

    assert_eq!(rani.root.leave_quota(DEWI_HERE), 12);
    assert!(!rani.act(|it| it.set_leave_quota(DEWI_HERE, 12)));
    assert!(!rani.act(|it| it.set_leave_quota(DEWI_HERE, 400)));
    assert!(rani.act(|it| it.set_leave_quota(DEWI_HERE, 18)));
    assert_eq!(rani.root.leave_quota(DEWI_HERE), 18);
    assert!(rani.act(|it| it.set_leave_quota(DEWI_HERE, 12)));
    let waiting = rani.waiting();
    assert_eq!(waiting.len(), 6);
    let back = Command::SetLeaveQuota {
        member: wire::MemberId::new(DEWI).expect("an ID"),
        days: None,
    };
    assert_eq!(waiting.last(), Some(&back));
}

#[test]
fn signing_out_takes_only_what_is_on_a_server() {
    let (_, mut rani) = owner();
    let before = rani.root.all().filter(|it| !it.is_on_server()).count();
    rani.root.forget_servers();
    assert_eq!(rani.root.id(), WorkspaceId::VACANT);
    assert!(rani.root.members().is_empty() && !rani.root.offers(Capability::Messages));
    let left = rani.root.all().filter(|it| !it.is_on_server()).count();
    assert_eq!((left, rani.root.all().count()), (before, before + 1));
    // Without a server the next run goes on with what this computer has.
    assert!(rani.root.leave_unlinked() && !rani.root.is_signed_in());
}
