//! Signing in, workspaces, and invitations on the wire.

use std::fmt::Debug;

use inupm_protocol::{
    Access, AccountInfo, Capability, CodeCheck, CodeOutcome, CodeRequest, CodeSent, Command,
    CommandId, Decline, Device, Devices, Done, ErrorBody, ErrorCode, GoogleFinish, GoogleOutcome,
    GoogleReturnProblem, GoogleStart, GoogleStarted, Invitation, InvitationKey, Invitations,
    Invite, InviteId, InviteLink, Invited, Join, Language, LinkChange, LinkRequest, LookAt,
    MemberId, Membership, NewWorkspace, ProfileField, ReturnTag, Secret, SessionInfo, SignedIn,
    SignedInDevice, System, Timestamp, WaitingInvitation, Ways, WorkspaceId, limits, sign_in,
    workspaces,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, from_str, from_value, json, to_string, to_value};

const SECRET: Secret = Secret::from_bytes([0x5e; 32]);
const AT: Timestamp = Timestamp::from_unix_millis(1_800_000_000_000);

fn id<T: TryFrom<u64>>(id: u64) -> T
where
    T::Error: Debug,
{
    id.try_into().expect("in range")
}

fn returns<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) {
    let text = to_string(value).expect("it can be written");
    assert_eq!(&from_str::<T>(&text).expect("it can be read"), value);
}

fn reads<T: DeserializeOwned + PartialEq + Debug>(from: Value, expected: &T) {
    assert_eq!(&from_value::<T>(from).expect("it can be read"), expected);
}

fn signed_in() -> SignedIn {
    let session = SessionInfo {
        memberships: vec![Membership {
            workspace: id(1 << 31),
            member: id(4),
            name: "Rakit".into(),
            people: 3,
            access: Access::Owner,
        }],
        account: Some(AccountInfo {
            email: "rani@rakit.test".into(),
            name: Some("Rani".into()),
        }),
        invitations: vec![invitation(Some(id(7)))],
        is_closed: true,
    };
    SignedIn {
        token: SECRET,
        session,
    }
}

fn invitation(id: Option<InviteId>) -> Invitation {
    Invitation {
        id,
        workspace: "Lain".into(),
        people: 2,
        by: "Sari".into(),
        access: Access::Guest,
        channel: Some("umum".into()),
    }
}

fn invitations() -> Invitations {
    let waiting = WaitingInvitation {
        id: id(7),
        email: "dewi@rakit.test".into(),
        access: Access::Guest,
        channel: Some(id(5)),
        by: id(1),
        sent_at: AT,
        is_mailed: true,
        expires_at: AT,
    };
    Invitations {
        waiting: vec![waiting],
        link: Some(InviteLink {
            url: "https://inupm.example/i/ab".into(),
            expires_at: AT,
        }),
    }
}

#[test]
fn signing_in_returns_as_it_was() {
    returns(&Ways { google: true });
    returns(&CodeRequest {
        email: "rani@rakit.test".into(),
        language: Language::Id,
        again: Some(SECRET),
    });
    returns(&CodeSent { attempt: SECRET });
    returns(&CodeCheck {
        attempt: SECRET,
        email: "rani@rakit.test".into(),
        code: "012345".into(),
    });
    for outcome in [
        CodeOutcome::SignedIn(signed_in()),
        CodeOutcome::Wrong { left: 4 },
        CodeOutcome::Expired,
        CodeOutcome::Void,
    ] {
        returns(&outcome);
    }
    returns(&GoogleStart {
        port: 50_000,
        tag: ReturnTag::from_bytes([3; 16]),
        verifier: SECRET,
    });
    returns(&GoogleStarted {
        url: "https://accounts.example/".into(),
    });
    returns(&GoogleFinish {
        code: SECRET,
        verifier: SECRET,
    });
    returns(&GoogleOutcome::SignedIn(signed_in()));
    returns(&GoogleOutcome::Failed);
    returns(&GoogleReturnProblem::Cancelled);
    returns(&ErrorBody {
        error: ErrorCode::TooMany,
        wait: Some(17),
    });
}

#[test]
fn workspaces_and_invitations_return_as_they_were() {
    returns(&NewWorkspace {
        key: CommandId::from_bytes([1; 16]),
        name: "Rakit".into(),
        channel: "umum".into(),
        project: "Gudang".into(),
        person: "Rani".into(),
    });
    returns(&invitation(None));
    returns(&LookAt { token: SECRET });
    for key in [
        InvitationKey::Id { id: id(7) },
        InvitationKey::Token { token: SECRET },
    ] {
        returns(&Join {
            invitation: key,
            person: "Dewi".into(),
        });
    }
    returns(&Decline { id: id(7) });
    returns(&Done {});
    returns(&Invite {
        emails: vec!["dewi@rakit.test".into()],
        access: Access::Guest,
        channel: Some(id(5)),
        language: Language::En,
    });
    let email = || "dewi@rakit.test".into();
    for outcome in [
        Invited::Sent(invitations()),
        Invited::Member { email: email() },
        Invited::Waiting { email: email() },
        Invited::NoChannel,
    ] {
        returns(&outcome);
    }
    for to in [LinkChange::On, LinkChange::Off, LinkChange::Renew] {
        returns(&LinkRequest { to });
    }
}

/// Other versions read these names, so they never change.
#[test]
fn the_names_stay() {
    let secret = "5e".repeat(32);
    let check = CodeCheck {
        attempt: SECRET,
        email: "a@b.test".into(),
        code: "012345".into(),
    };
    assert_eq!(
        to_value(check).unwrap(),
        json!({ "attempt": secret, "email": "a@b.test", "code": "012345" })
    );
    let outcome = to_value(CodeOutcome::SignedIn(signed_in())).unwrap();
    assert_eq!(outcome["result"], "signed_in");
    assert_eq!(outcome["token"], json!(secret));
    assert_eq!(outcome["session"]["account"]["email"], "rani@rakit.test");
    assert_eq!(
        to_value(CodeOutcome::Wrong { left: 2 }).unwrap(),
        json!({ "result": "wrong", "left": 2 })
    );
    assert_eq!(
        to_value(InvitationKey::Id { id: id(7) }).unwrap(),
        json!({ "by": "id", "id": 7 })
    );
    assert_eq!(
        to_value(LinkRequest {
            to: LinkChange::Renew
        })
        .unwrap(),
        json!({ "to": "renew" })
    );
    let commands = [
        Command::RenameWorkspace { name: "A".into() },
        Command::SetHoliday {
            day: inupm_protocol::Day::FIRST_IN_APP,
            name: Some("Nyepi".into()),
        },
        Command::SetLeaveQuota {
            member: id(3),
            days: None,
        },
        Command::ChangeProfile {
            to: ProfileField::Job { value: "B".into() },
        },
        Command::SetAccess {
            member: id(3),
            to: Access::Admin,
            only_if: None,
        },
        Command::DeactivateMember { member: id(3) },
        Command::RestoreMember { member: id(3) },
    ];
    assert_eq!(
        to_value(commands).unwrap(),
        json!([
            { "command": "rename_workspace", "name": "A" },
            { "command": "set_holiday", "day": 20_727, "name": "Nyepi" },
            { "command": "set_leave_quota", "member": 3 },
            { "command": "change_profile", "to": { "field": "job", "value": "B" } },
            { "command": "set_access", "member": 3, "to": "admin" },
            { "command": "deactivate_member", "member": 3 },
            { "command": "restore_member", "member": 3 },
        ])
    );
    assert_eq!(
        to_value(Capability::STEP_2).unwrap(),
        json!([
            "messages",
            "channel_members",
            "tasks",
            "members",
            "invitations",
            "profile",
            "workspace_name"
        ])
    );
    let workspace: WorkspaceId = id(1 << 31);
    assert_eq!(
        workspaces::invitation_withdraw(workspace, id(7)),
        "/v1/workspaces/2147483648/invitations/7/withdraw"
    );
    let tag = ReturnTag::from_bytes([3; 16]);
    assert_eq!(
        sign_in::google_return(tag),
        format!("/google/{}", "03".repeat(16))
    );
}

/// What step 1 said is still enough, in both directions.
#[test]
fn an_older_counterpart_can_go_on() {
    let old = json!({ "memberships": [{ "workspace": 1, "member": 2, "name": "A" }] });
    let expected = SessionInfo {
        memberships: vec![Membership {
            workspace: id(1),
            member: id::<MemberId>(2),
            name: "A".into(),
            people: 0,
            access: Access::Unknown,
        }],
        account: None,
        invitations: Vec::new(),
        is_closed: false,
    };
    reads(old, &expected);
    reads(
        json!({ "error": "failed" }),
        &ErrorBody::from(ErrorCode::Failed),
    );
    assert_eq!(
        to_value(ErrorBody::from(ErrorCode::Failed)).unwrap(),
        json!({ "error": "failed" })
    );
}

#[test]
fn a_device_is_told_in_plain_words() {
    let device = Device {
        system: System::Macos,
        name: "Mac Rani".into(),
    };
    assert_eq!(
        to_value(&device).unwrap(),
        json!({ "system": "macos", "name": "Mac Rani" })
    );
    returns(&Devices {
        devices: vec![SignedInDevice {
            id: 4,
            since: AT,
            is_this: true,
            device,
        }],
    });
    reads(json!({ "system": "brand_new" }), &Device::default());
}

#[test]
fn every_open_list_knows_the_unknown() {
    let new = || json!({ "result": "brand_new", "more": 1 });
    reads(new(), &CodeOutcome::Unknown);
    reads(new(), &GoogleOutcome::Failed);
    reads(new(), &Invited::Unknown);
    reads(json!({ "by": "phone" }), &InvitationKey::Unknown);
    reads(json!("brand_new"), &Language::Unknown);
    reads(json!("brand_new"), &LinkChange::Unknown);
    reads(json!("brand_new"), &GoogleReturnProblem::Failed);
    reads(json!({ "way": 1 }), &Ways::default());
}

#[test]
fn a_secret_is_exact_and_never_shown() {
    let text = "5e".repeat(32);
    assert_eq!(SECRET.reveal(), text);
    for wrong in ["5E".repeat(32), "5e".repeat(31), "é".repeat(32)] {
        assert!(from_value::<Secret>(json!(wrong)).is_err());
    }
    let shown = format!(
        "{:?} {:?} {:?} {:?}",
        SECRET,
        signed_in(),
        CodeCheck {
            attempt: SECRET,
            email: "a@b.test".into(),
            code: "012345".into()
        },
        invitations().link,
    );
    assert!(!shown.contains("5e5e") && !shown.contains("012345") && !shown.contains("/i/"));
}

#[test]
fn a_pasted_invitation_is_found() {
    let token = "5e".repeat(32);
    for pasted in [
        token.clone(),
        format!("  https://inupm.example/i/{token}\n"),
        format!("http://127.0.0.1:8787/i/{token}/"),
    ] {
        assert_eq!(workspaces::read_invitation(&pasted), Some(SECRET));
    }
    for pasted in [
        String::new(),
        "https://inupm.example/i/".into(),
        format!("x{token}"),
    ] {
        assert_eq!(workspaces::read_invitation(&pasted), None);
    }
}

#[test]
fn an_address_has_one_form() {
    let clean = |text: &str| limits::clean_email(text);
    assert_eq!(
        clean(" Rani.S+1@Rakit.Test\n").as_deref(),
        Some("rani.s+1@rakit.test")
    );
    let long = format!("{}@rakit.test", "a".repeat(65));
    for wrong in [
        "",
        "rani",
        "@rakit.test",
        "rani@rakit",
        "rani@@rakit.test",
        "a@b@c.test",
        ".rani@rakit.test",
        "ra..ni@rakit.test",
        "rani@-rakit.test",
        "rani@rakit..test",
        "rani@rakit.test\r\nBcc: x@y.test",
        "Rani <rani@rakit.test>",
        "rаni@rakit.test",
        &long,
    ] {
        assert_eq!(clean(wrong), None, "{wrong}");
    }
}
