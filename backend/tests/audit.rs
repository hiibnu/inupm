//! What is noted about running a workspace, and who may read it. Section 106 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{
    device::{MALFORMED, NOT_THERE, Refusal, SIGNED_OUT, known, new_workspace},
    mailbox::address,
    *,
};
use inupm_protocol::{
    Access, AuditEntry, AuditId, AuditPage, Audited, Command, Decline, Done, InvitationKey, Invite,
    Invited, Language, LinkChange, MemberId, Membership, RuleDeed, RuleHome, RuleId, RulePlan,
    RuleTrigger,
    audit::audit,
    limits,
    workspaces::{self, DECLINE, WORKSPACES},
};
use inupm_server::MIGRATOR;
use reqwest::Method;
use sqlx::PgPool;

impl Person {
    async fn audit(&self, before: Option<AuditId>) -> Result<AuditPage, Refusal> {
        self.device().get(&audit(self.workspace, before)).await
    }

    /// What was noted after this many entries, the oldest first.
    async fn noted(&self, known: &mut usize) -> Vec<(MemberId, Audited)> {
        let page = self.audit(None).await.unwrap();
        assert!(!page.has_older);
        let new = page.entries.iter().rev().skip(*known);
        *known = page.entries.len();
        new.map(|it| (it.by, it.what.clone())).collect()
    }
}

fn set(member: MemberId, to: Access) -> Command {
    Command::SetAccess {
        member,
        to,
        only_if: None,
    }
}

fn asks(emails: &[&str]) -> Invite {
    Invite {
        emails: emails.iter().map(|it| (*it).to_owned()).collect(),
        access: Access::Member,
        channel: None,
        language: Language::Id,
    }
}

fn invited(email: &str, access: Access) -> Audited {
    let email = email.to_owned();
    Audited::Invited { email, access }
}

fn plan(home: RuleHome, name: &str, member: MemberId) -> RulePlan {
    RulePlan {
        name: name.to_owned(),
        home,
        trigger: RuleTrigger::Words {
            words: vec!["rusak".to_owned()],
        },
        conditions: vec![],
        deeds: vec![RuleDeed::Tell {
            member,
            text: "Ada".to_owned(),
        }],
    }
}

fn rule_id() -> RuleId {
    RuleId::try_from(fresh()).unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_new_workspace_is_noted_once(pool: PgPool) {
    let world = World::new(pool).await;
    let device = known(&world, &address("tono")).await;
    let wanted = new_workspace("Baru");
    let made: Membership = device.post(WORKSPACES, &wanted).await.unwrap();
    let again: Membership = device.post(WORKSPACES, &wanted).await.unwrap();
    assert_eq!(made, again);
    let person = device.person(&made);
    let page = person.audit(None).await.unwrap();
    let [entry] = &page.entries[..] else {
        panic!("{page:?}");
    };
    assert_eq!((entry.by, &entry.what), (person.id, &Audited::Created));
    let now = time::OffsetDateTime::now_utc().unix_timestamp() * 1000;
    assert!((now - entry.at.unix_millis()).abs() < 60_000);
    // One that is older than the audit has nothing.
    assert_eq!(world.rani.audit(None).await.unwrap(), AuditPage::default());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn access_is_noted_if_it_changes(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let seen = &mut 0;
    let raise = batch(vec![set(budi.id, Access::Admin)]);
    rani.send(&raise).await;
    // The same batch again, the same access, and one that it is not any more.
    rani.send(&raise).await;
    rani.act(set(budi.id, Access::Admin)).await;
    let late = Command::SetAccess {
        member: budi.id,
        to: Access::Guest,
        only_if: Some(Access::Member),
    };
    rani.act(late).await;
    let raised = Audited::Access {
        member: budi.id,
        from: Access::Member,
        to: Access::Admin,
    };
    assert_eq!(rani.noted(seen).await, [(rani.id, raised)]);

    // Refused, alone and after something that would have been noted.
    dewi.try_to(set(dewi.id, Access::Owner)).await;
    budi.try_to(Command::DeactivateMember { member: rani.id })
        .await;
    rani.try_to(Command::DeactivateMember { member: rani.id })
        .await;
    let both = vec![
        set(dewi.id, Access::Admin),
        Command::DeactivateMember { member: budi.id },
        set(rani.id, Access::Member),
    ];
    let answer = rani.send(&batch(both)).await;
    assert_ne!(answer.outcome, inupm_protocol::Outcome::Accepted);
    assert_eq!(rani.noted(seen).await, []);

    let member = dewi.id;
    for command in [
        Command::DeactivateMember { member },
        Command::DeactivateMember { member },
        Command::RestoreMember { member },
        Command::RestoreMember { member },
    ] {
        budi.act(command).await;
    }
    dewi.act(Command::DeactivateMember { member }).await;
    rani.act(Command::RenameWorkspace {
        name: "Lain lagi".to_owned(),
    })
    .await;
    let expected = [
        (budi.id, Audited::Deactivated { member }),
        (budi.id, Audited::Restored { member }),
        (dewi.id, Audited::Deactivated { member }),
    ];
    assert_eq!(rani.noted(seen).await, expected);
    assert_eq!(world.sari.audit(None).await, Ok(AuditPage::default()));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn invitations_are_noted_and_not_logged(pool: PgPool) {
    logs::listen();
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    rani.act(set(budi.id, Access::Admin)).await;
    let seen = &mut 1;
    let mut emails = ["a", "b", "c"].map(address);
    emails.sort_unstable();
    let [one, two, three] = &emails;
    let sent = budi.invite(&asks(&[two, one, two])).await.unwrap();
    let Invited::Sent(list) = sent else {
        panic!("{sent:?}");
    };
    let expected = [one, two].map(|it| (budi.id, invited(it, Access::Member)));
    assert_eq!(rani.noted(seen).await, expected);

    // All or none.
    let some = rani.invite(&asks(&[three, one])).await.unwrap();
    assert!(matches!(some, Invited::Waiting { .. }), "{some:?}");
    let some = rani.invite(&asks(&[three, &rani.email])).await.unwrap();
    assert!(matches!(some, Invited::Member { .. }), "{some:?}");
    let some = rani.invite(&asks(&[three, "nobody"])).await;
    assert_eq!(some, Err(MALFORMED));
    world
        .run("UPDATE invitations SET sent_at = now() - interval '1 hour'")
        .await;
    let id_of = |email: &String| {
        list.waiting
            .iter()
            .find(|it| it.email == *email)
            .unwrap()
            .id
    };
    let resend = workspaces::invitation_resend(rani.workspace, id_of(one));
    let (status, _) = rani
        .device()
        .raw(Method::POST, &resend, String::new())
        .await;
    assert_eq!(status, 200);
    assert_eq!(rani.noted(seen).await, []);

    let withdraw = workspaces::invitation_withdraw(rani.workspace, id_of(one));
    for _ in 0..2 {
        let (status, _) = rani
            .device()
            .raw(Method::POST, &withdraw, String::new())
            .await;
        assert_eq!(status, 200);
    }
    let email = one.clone();
    let withdrawn = (rani.id, Audited::InviteWithdrawn { email });
    assert_eq!(rani.noted(seen).await, [withdrawn]);

    let decline = Decline { id: id_of(two) };
    for address in [three, two] {
        let device = known(&world, address).await;
        for _ in 0..2 {
            assert_eq!(device.post(DECLINE, &decline).await, Ok(Done {}));
        }
    }
    let email = two.clone();
    let declined = (budi.id, Audited::InviteDeclined { email });
    assert_eq!(rani.noted(seen).await, [declined]);

    let log = logs::all();
    assert!(log.contains("/v1/workspaces/{workspace}/audit"));
    for hidden in &emails {
        assert!(!log.contains(hidden), "a log tells {hidden}");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn coming_and_the_link_are_noted(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let seen = &mut 0;
    for to in [LinkChange::Off, LinkChange::On, LinkChange::On] {
        rani.link(to).await.unwrap();
    }
    rani.link(LinkChange::Renew).await.unwrap();
    let key = rani.link_token().await;
    let on = (rani.id, Audited::Link { is_on: true });
    let renewed = (rani.id, Audited::LinkRenewed);
    assert_eq!(rani.noted(seen).await, [on, renewed]);

    // By the link, again with the same link, and by mail as a guest.
    let tono = known(&world, &address("tono")).await;
    let came = tono.join(key, "Tono").await.unwrap();
    assert_eq!(tono.join(key, "Tono").await.unwrap(), came);
    let email = address("tamu");
    let ask = Invite {
        access: Access::Guest,
        channel: Some(rani.channel("umum").await),
        ..asks(&[&email])
    };
    let Ok(Invited::Sent(list)) = rani.invite(&ask).await else {
        panic!("not sent");
    };
    let tamu = known(&world, &email).await;
    let by_id = InvitationKey::Id {
        id: list.waiting[0].id,
    };
    let guest = tamu.join(by_id, "Tamu").await.unwrap();
    assert_eq!(tamu.join(by_id, "Tamu").await.unwrap(), guest);
    let access = Access::Member;
    let expected = [
        (came.member, Audited::Joined { access }),
        (rani.id, invited(&email, Access::Guest)),
        (
            guest.member,
            Audited::Joined {
                access: Access::Guest,
            },
        ),
    ];
    assert_eq!(rani.noted(seen).await, expected);

    for _ in 0..2 {
        rani.link(LinkChange::Off).await.unwrap();
    }
    let off = (rani.id, Audited::Link { is_on: false });
    assert_eq!(rani.noted(seen).await, [off]);

    // Whoever was sent away comes back only by a manager. The link ends with
    // them, and nobody switched it.
    rani.link_token().await;
    let member = came.member;
    rani.act(Command::DeactivateMember { member }).await;
    let key = rani.link_token().await;
    assert_eq!(tono.join(key, "Tono").await, Err(NOT_THERE));
    rani.act(Command::RestoreMember { member }).await;
    assert_eq!(tono.join(key, "Tono").await.unwrap().member, member);
    let expected = [
        Audited::Link { is_on: true },
        Audited::Deactivated { member },
        Audited::Link { is_on: true },
        Audited::Restored { member },
    ];
    assert_eq!(rani.noted(seen).await, expected.map(|it| (rani.id, it)));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn rules_are_noted_with_the_name_of_then(pool: PgPool) {
    logs::listen();
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    rani.act(set(budi.id, Access::Admin)).await;
    let seen = &mut 1;
    let keuangan = rani.channel("keuangan").await;
    let hidden = RuleHome::Channel {
        conversation: keuangan,
    };
    let rule = rule_id();
    let makes = |name| Command::CreateRule {
        id: rule,
        plan: plan(hidden, name, dewi.id),
    };
    budi.try_to(makes("Bukan")).await;
    let create = batch(vec![makes("Gaji")]);
    dewi.send(&create).await;
    dewi.send(&create).await;
    let changes = |name, home| Command::ChangeRule {
        rule,
        plan: plan(home, name, dewi.id),
    };
    for command in [
        changes("Upah", hidden),
        changes("Upah", hidden),
        Command::SwitchRule { rule, is_on: false },
        Command::SwitchRule { rule, is_on: false },
        Command::DeleteRule { rule },
        Command::DeleteRule { rule },
    ] {
        dewi.act(command).await;
    }
    for _ in 0..2 {
        rani.act(Command::RestoreRule { rule }).await;
    }
    // The same plan by somebody else is a change: it runs as them.
    rani.act(changes("Upah", hidden)).await;
    let all = |names: [Option<&str>; 6]| {
        let [made, changed, switched, deleted, restored, taken] =
            names.map(|it| it.map(str::to_owned));
        [
            (dewi.id, Audited::RuleMade { rule, name: made }),
            (
                dewi.id,
                Audited::RuleChanged {
                    rule,
                    name: changed,
                },
            ),
            (
                dewi.id,
                Audited::RuleSwitched {
                    rule,
                    name: switched,
                    is_on: false,
                },
            ),
            (
                dewi.id,
                Audited::RuleDeleted {
                    rule,
                    name: deleted,
                },
            ),
            (
                rani.id,
                Audited::RuleMade {
                    rule,
                    name: restored,
                },
            ),
            (rani.id, Audited::RuleChanged { rule, name: taken }),
        ]
    };
    let upah = Some("Upah");
    let named = all([Some("Gaji"), upah, upah, upah, upah, upah]);
    assert_eq!(rani.noted(seen).await, named);

    // Another manager is not in the private channel.
    assert_eq!(budi.noted(&mut 1).await, all([None; 6]));
    let (_, body) = budi.get(&audit(budi.workspace, None)).await;
    assert!(!body.contains("Upah") && !body.contains("Gaji"));
    rani.act(adds(keuangan, budi.id)).await;
    assert_eq!(budi.noted(&mut 1).await, named);
    rani.act(removes(keuangan, budi.id)).await;
    assert_eq!(budi.noted(&mut 1).await, all([None; 6]));
    // What counts is where it was then, also after it moved and was deleted.
    let open = RuleHome::Channel {
        conversation: rani.channel("umum").await,
    };
    rani.act(changes("Terbuka", open)).await;
    rani.act(Command::DeleteRule { rule }).await;
    let mut entries = budi.noted(&mut 1).await;
    let name = Some("Terbuka".to_owned());
    let gone = Audited::RuleDeleted { rule, name };
    assert_eq!(entries.pop(), Some((rani.id, gone)));
    let name = Some("Terbuka".to_owned());
    let moved = Audited::RuleChanged { rule, name };
    assert_eq!(entries.pop(), Some((rani.id, moved)));
    assert_eq!(entries, all([None; 6]));
    assert!(!logs::all().contains("Terbuka"));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_managers_learn_of_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let mut live = dewi.follow(&dewi.copy().await).await;
    let email = address("tono");
    rani.invite(&asks(&[&email])).await.unwrap();
    rani.act(set(budi.id, Access::Admin)).await;
    assert_eq!(budi.audit(None).await.unwrap().entries.len(), 2);
    let path = audit(rani.workspace, None);
    let bad = format!("{path}?before=x");
    let missing = path.replace(&rani.workspace.to_string(), "2999999999");
    let nothing = dewi.get(&missing).await;
    assert_eq!(nothing.0, 404);
    // Somebody who manages another workspace, and one who manages none.
    for person in [dewi, sari] {
        for path in [&path, &bad] {
            assert_eq!(person.get(path).await, nothing);
        }
    }
    for before in ["x", "0", "-1", "36028797018963968", ""] {
        let path = format!("{path}?before={before}");
        let answer = rani.device().get::<AuditPage>(&path).await;
        assert_eq!(answer, Err(MALFORMED), "{before}");
    }
    let nobody = world.device().get::<AuditPage>(&path).await;
    assert_eq!(nobody, Err(SIGNED_OUT));
    let (status, _) = rani.device().raw(Method::POST, &path, String::new()).await;
    assert_eq!(status, 405);

    // Whoever just lost it, as a member, a guest, and somebody who left.
    for to in [Access::Member, Access::Guest] {
        rani.act(set(budi.id, to)).await;
        assert_eq!(budi.get(&path).await, nothing);
    }
    rani.act(set(budi.id, Access::Admin)).await;
    assert_eq!(budi.get(&path).await.0, 200);
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    assert_eq!(budi.get(&path).await, nothing);

    // Nobody else hears that there is anything.
    let mut copy = dewi.copy().await;
    let seq = rani.say_seq(rani.channel("umum").await).await;
    while live.delivery().await.to < seq {}
    copy.follow_to(&mut dewi.follow(&copy).await, seq).await;
    let (_, snapshot) = dewi
        .get(&inupm_protocol::http::snapshot(dewi.workspace))
        .await;
    for told in [&live.heard, &snapshot] {
        assert!(!told.contains(&email) && !told.contains("invited"));
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn pages_go_on_where_the_last_one_ended(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    // All at one moment, and those of two workspaces between each other.
    world
        .run(
            "INSERT INTO audit_entries (workspace_id, by_id, at, what)
            SELECT m.workspace_id, m.id, now(), '{\"what\":\"link_renewed\"}'
            FROM generate_series(1, 200) AS i, members m
            WHERE m.name IN ('Rani', 'Sari') ORDER BY i, m.id",
        )
        .await;
    let first = rani.audit(None).await.unwrap();
    assert_eq!(
        (first.entries.len(), first.has_older),
        (limits::AUDIT_PAGE, true)
    );
    let last = |page: &AuditPage| page.entries.last().map(|it| it.id);
    // What comes meanwhile moves nothing.
    rani.link(LinkChange::On).await.unwrap();
    let second = rani.audit(last(&first)).await.unwrap();
    assert_eq!(
        (second.entries.len(), second.has_older),
        (limits::AUDIT_PAGE, false)
    );
    let end = rani.audit(last(&second)).await.unwrap();
    assert_eq!(end, AuditPage::default());
    let all: Vec<&AuditEntry> = first.entries.iter().chain(&second.entries).collect();
    assert!(all.is_sorted_by(|a, b| a.id > b.id));
    assert!(all.iter().all(|it| it.by == rani.id && it.at == all[0].at));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn entries_go_after_a_year(pool: PgPool) {
    let mut world = World::new(pool).await;
    world.rani.link(LinkChange::On).await.unwrap();
    let insert = "
        INSERT INTO audit_entries (workspace_id, by_id, at, what)
        SELECT m.workspace_id, m.id, now() - make_interval(days => $1, hours => $2),
            '{\"what\":\"link_renewed\"}'
        FROM generate_series(1, $3) AS i, members m WHERE m.name = 'Rani'
    ";
    let days = i32::try_from(limits::AUDIT_DAYS).unwrap();
    // More than one step, and one that has an hour left.
    for (hours, count) in [(1, 1_100), (-1, 1)] {
        let query = sqlx::query(insert).bind(days).bind(hours).bind(count);
        query.execute(&world.pool).await.unwrap();
    }
    let seq = world.rani.snapshot().await.seq;
    world.restart().await;
    let old = "SELECT count(*) FROM audit_entries WHERE at < now() - interval '365 days'";
    world.until(old, 0).await;
    let left = world.rani.noted(&mut 0).await;
    let what: Vec<_> = left.into_iter().map(|(_, what)| what).collect();
    // The newest by its ID is the one that was put in last.
    assert_eq!(what, [Audited::Link { is_on: true }, Audited::LinkRenewed]);
    assert_eq!(world.rani.snapshot().await.seq, seq);
}
