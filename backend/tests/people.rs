//! Workspaces, the commands about people, and that an owner always stays.
#![cfg(debug_assertions)]

mod common;

use common::{
    device::{MALFORMED, TOO_MANY, new_workspace},
    mailbox::address,
    *,
};
use inupm_protocol::{
    Access, ChatLine, Command, ConversationId, GoodbyeReason, MemberId, Membership, MessageContent,
    NewWorkspace, Outcome, ProfileField, Record, RecordKey, RefusalReason, Scope, limits,
    workspaces::WORKSPACES,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn gives(member: MemberId, to: Access) -> Command {
    Command::SetAccess {
        member,
        to,
        only_if: None,
    }
}

fn deactivates(member: MemberId) -> Command {
    Command::DeactivateMember { member }
}

fn restores(member: MemberId) -> Command {
    Command::RestoreMember { member }
}

fn renames(name: &str) -> Command {
    let name = name.to_owned();
    Command::RenameWorkspace { name }
}

fn calls_me(value: &str) -> Command {
    let value = value.to_owned();
    let to = ProfileField::Name { value };
    Command::ChangeProfile { to }
}

fn works_as(value: &str) -> Command {
    let value = value.to_owned();
    let to = ProfileField::Job { value };
    Command::ChangeProfile { to }
}

/// The lines in a channel with their authors, the oldest first.
fn lines(copy: &Copy, channel: ConversationId) -> Vec<(MemberId, ChatLine)> {
    let messages = copy.messages().into_iter();
    let messages = messages.filter(|it| it.conversation == channel);
    let lines = messages.filter_map(|it| match &it.content {
        MessageContent::Line { line } => Some((it.author, line.clone())),
        _ => None,
    });
    lines.collect()
}

fn members(copy: &Copy, channel: ConversationId) -> Vec<MemberId> {
    let mut channels = copy.conversations();
    channels
        .find(|it| it.id == channel)
        .unwrap()
        .members
        .clone()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_new_workspace_has_what_it_begins_with(pool: PgPool) {
    let world = World::new(pool).await;
    let (device, _) = world.device().sign_in(&address("rani")).await;
    let wanted = new_workspace("Kopi Kita");
    // Twice at once and once more are one workspace.
    let (one, two) = tokio::join!(
        device.post::<Membership>(WORKSPACES, &wanted),
        device.post::<Membership>(WORKSPACES, &wanted)
    );
    let made = one.unwrap();
    assert_eq!(two.unwrap(), made);
    assert_eq!(device.post(WORKSPACES, &wanted).await, Ok(made.clone()));
    assert_eq!((made.people, made.access), (1, Access::Owner));
    let session = device.session().await.unwrap();
    assert_eq!(session.memberships, std::slice::from_ref(&made));
    assert_eq!(session.account.unwrap().name.as_deref(), Some("Rani"));

    let rani = device.person(&made);
    let copy = rani.copy().await;
    let umum = rani.channel("umum").await;
    assert_eq!(members(&copy, umum), [rani.id]);
    let projects: Vec<_> = copy.projects().collect();
    let private: Vec<_> = projects.iter().map(|it| it.is_private).collect();
    assert_eq!(private, [false, true]);
    assert!(projects.iter().all(|it| it.stages.len() == 5));
    // Everything in it works like in any other.
    rani.say(umum, "Halo").await;
    rani.plan(projects[0].id, "Beli kopi").await;

    // The same key of someone else is theirs.
    let (other, _) = world.device().sign_in(&address("budi")).await;
    let theirs: Membership = other.post(WORKSPACES, &wanted).await.unwrap();
    assert_ne!(theirs.workspace, made.workspace);
    // Several for one person, and nobody else learns of them.
    let second = device.found("Kedua").await;
    let session = device.session().await.unwrap();
    assert_eq!(session.memberships.len(), 2);
    assert_eq!(other.session().await.unwrap().memberships.len(), 1);
    let mut stranger = other.person(&theirs);
    stranger.workspace = second.workspace;
    let snapshot = inupm_protocol::http::snapshot(second.workspace);
    assert_eq!(stranger.get(&snapshot).await.0, 404);
    assert_eq!(stranger.try_open().await, 404);

    let wrong: [fn(&mut NewWorkspace); 8] = [
        |it| it.name = " ".to_owned(),
        |it| it.name = "x".repeat(limits::WORKSPACE_NAME + 1),
        |it| it.name = "a\nb".to_owned(),
        |it| it.person = String::new(),
        |it| it.person = "x".repeat(limits::PERSON_NAME + 1),
        |it| it.project = String::new(),
        |it| it.channel = "Bukan Nama".to_owned(),
        |it| it.channel = String::new(),
    ];
    for change in wrong {
        let mut wanted = new_workspace("Baru");
        change(&mut wanted);
        let made = device.post::<Membership>(WORKSPACES, &wanted).await;
        assert_eq!(made, Err(MALFORMED));
    }
    let full = "UPDATE daily_counts SET count = 10 WHERE kind = 'workspace_account'";
    world.run(full).await;
    let another = new_workspace("Baru");
    let over = device.post::<Membership>(WORKSPACES, &another).await;
    assert_eq!(over, Err(TOO_MANY));
    // What is there already is no new one.
    assert_eq!(device.post(WORKSPACES, &wanted).await, Ok(made));
}

/// Also the one that private projects would have had, which get another one.
#[sqlx::test(migrator = "MIGRATOR")]
async fn the_first_project_can_have_any_prefix(pool: PgPool) {
    let world = World::new(pool).await;
    let (device, _) = world.device().sign_in(&address("rani")).await;
    let mut wanted = new_workspace("Raya");
    wanted.project = "Proyek Raya".to_owned();
    let made: Membership = device.post(WORKSPACES, &wanted).await.unwrap();
    let copy = device.person(&made).copy().await;
    let prefixes: Vec<_> = copy.projects().map(|it| it.prefix.as_str()).collect();
    assert_eq!(prefixes, ["PR", "PB"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn names_reach_everyone(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let mut copy = rani.copy().await;
    let mut live = rani.follow(&copy).await;
    dewi.act(calls_me("  Dewi   Lestari ")).await;
    dewi.act(works_as("Gudang")).await;
    let seq = rani.act(renames("Rakit Jaya")).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(rani).await;
    let Some(Record::Member(it)) = copy.records.get(&RecordKey::Member { id: dewi.id }) else {
        panic!("Dewi is there");
    };
    assert_eq!((&*it.name, &*it.job), ("Dewi Lestari", "Gudang"));
    let account = dewi.device().session().await.unwrap();
    assert_eq!(
        account.account.unwrap().name.as_deref(),
        Some("Dewi Lestari")
    );
    assert_eq!(account.memberships[0].name, "Rakit Jaya");

    // The same again is nothing. A job may be empty, a name may not.
    for same in [renames("Rakit Jaya"), renames(" Rakit  Jaya ")] {
        assert_eq!(rani.act(same).await, seq);
    }
    assert_eq!(dewi.act(works_as("Gudang")).await, seq);
    assert!(dewi.act(works_as(" ")).await > seq);
    let long = "x".repeat(200);
    for wrong in [calls_me(" "), calls_me(&long), works_as(&long)] {
        assert_eq!(dewi.try_to(wrong).await, refused(INVALID));
    }
    assert_eq!(rani.try_to(renames("")).await, refused(INVALID));
    assert_eq!(rani.try_to(renames(&long)).await, refused(INVALID));
    let unknown = Command::ChangeProfile {
        to: ProfileField::Unknown,
    };
    let unsupported = refused(RefusalReason::Unsupported);
    assert_eq!(dewi.try_to(unknown).await, unsupported);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_managers_change_people_and_only_owners_change_owners(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let unavailable = refused(UNAVAILABLE);
    let nobody = MemberId::new(MemberId::LIMIT - 1).unwrap();
    // A member and then a guest may do nothing of it. What is not there and
    // what is not allowed look the same.
    let everything = |who: MemberId| {
        [
            gives(who, Access::Admin),
            gives(who, Access::Member),
            gives(who, Access::Owner),
            deactivates(who),
            restores(who),
        ]
    };
    for _ in 0..2 {
        for who in [rani.id, budi.id, sari.id, nobody] {
            for command in everything(who) {
                assert_eq!(dewi.try_to(command).await, unavailable);
            }
        }
        for command in [gives(dewi.id, Access::Admin), renames("Punyaku")] {
            assert_eq!(dewi.try_to(command).await, unavailable);
        }
        rani.act(gives(dewi.id, Access::Guest)).await;
    }
    // The owner of another company.
    for who in [sari.id, nobody] {
        for command in everything(who) {
            assert_eq!(rani.try_to(command).await, unavailable);
        }
    }

    // An admin does all of it, but not to owners.
    rani.act(gives(dewi.id, Access::Admin)).await;
    dewi.act(renames("Rakit Dua")).await;
    for command in everything(rani.id) {
        assert_eq!(dewi.try_to(command).await, unavailable);
    }
    for to in [Access::Owner, Access::Unknown] {
        assert_ne!(dewi.try_to(gives(budi.id, to)).await, Outcome::Accepted);
    }
    dewi.act(gives(budi.id, Access::Admin)).await;
    dewi.act(deactivates(budi.id)).await;
    // Nobody gives access to someone who is out.
    assert_eq!(
        dewi.try_to(gives(budi.id, Access::Member)).await,
        unavailable
    );
    dewi.act(restores(budi.id)).await;
    rani.act(gives(budi.id, Access::Owner)).await;
    rani.act(deactivates(budi.id)).await;
    assert_eq!(dewi.try_to(restores(budi.id)).await, unavailable);
    let seq = rani.act(restores(budi.id)).await;

    // An undo that comes too late does nothing.
    let undo = Command::SetAccess {
        member: budi.id,
        to: Access::Member,
        only_if: Some(Access::Admin),
    };
    assert_eq!(rani.act(undo).await, seq);
    assert_eq!(rani.copy().await.access(budi.id), Some(Access::Owner));
    // Within a batch, the rights are those after the command before.
    let lowers_herself = batch(vec![gives(dewi.id, Access::Member), renames("Rakit Tiga")]);
    let answer = dewi.send(&lowers_herself).await;
    assert!(matches!(answer.outcome, Outcome::Refused(it) if it.command == 1));
    let leaves = batch(vec![deactivates(dewi.id), calls_me("Hantu")]);
    let answer = dewi.send(&leaves).await;
    assert!(matches!(answer.outcome, Outcome::Refused(it) if it.command == 1));
    assert_eq!(rani.copy().await.access(dewi.id), Some(Access::Admin));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_change_of_access_moves_the_open_places(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let [umum, keuangan] = [dewi.channel("umum").await, dewi.channel("keuangan").await];
    let gudang = dewi.project("Gudang").await;
    rani.plan(gudang, "Rak").await;
    let leaves = Command::RemoveFromChannel {
        conversation: umum,
        member: dewi.id,
    };
    dewi.act(leaves).await;
    let mut copy = dewi.copy().await;
    let away = copy.clone();
    let mut live = dewi.follow(&copy).await;
    let (open, project) = (
        Scope::Conversation { id: umum },
        Scope::Project { id: gudang },
    );

    let seq = rani.act(gives(dewi.id, Access::Guest)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(!copy.has(open) && !copy.has(project));
    assert!(copy.has(Scope::Conversation { id: keuangan }));
    copy.must_match(dewi).await;
    let seq = rani.act(gives(dewi.id, Access::Member)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.has(open) && copy.has(project));
    copy.must_match(dewi).await;
    // The same for someone who was offline all the time.
    let mut late = away;
    let mut live = dewi.follow(&late).await;
    late.follow_to(&mut live, seq).await;
    late.must_match(dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_is_out_is_out_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let [umum, keuangan] = [rani.channel("umum").await, rani.channel("keuangan").await];
    let gudang = dewi.project("Gudang").await;
    let task = dewi.plan(gudang, "Rak").await;
    // Dewi leads neither channel. Rani leads both, and Budi stays.
    rani.act(gives(dewi.id, Access::Owner)).await;
    let before = rani.copy().await;
    let mut out = rani.follow(&before).await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;

    let seq = dewi.act(deactivates(rani.id)).await;
    assert_eq!(out.goodbye().await, GoodbyeReason::Removed);
    assert!(out.is_closed().await);
    assert_eq!(
        rani.get(&inupm_protocol::http::snapshot(rani.workspace))
            .await
            .0,
        404
    );
    assert_eq!(rani.post(&batch(vec![calls_me("Hantu")])).await.0, 404);
    assert_eq!(rani.try_open().await, 404);
    assert_eq!(rani.device().session().await.unwrap().memberships.len(), 0);
    copy.follow_to(&mut live, seq).await;
    copy.must_match(budi).await;
    assert!(!members(&copy, umum).contains(&rani.id));
    // They said goodbye themselves, and whoever came first leads now.
    let heir = ChatLine::Manager {
        member: dewi.id,
        is_manager: true,
    };
    let said = [(rani.id, heir), (rani.id, ChatLine::Left)];
    assert_eq!(lines(&copy, umum), said);
    assert_eq!(lines(&dewi.copy().await, keuangan), said);
    assert!(copy.task(task).is_some());

    // Dewi is alone in the private channel, so it stays hers.
    dewi.act(gives(budi.id, Access::Owner)).await;
    dewi.act(deactivates(dewi.id)).await;
    let there = "SELECT count(*) FROM conversation_members i JOIN conversations c
        ON c.id = i.conversation_id WHERE c.is_private";
    assert_eq!(world.number(there).await, 1);

    // Back, but in no channel, and up to date from where they were.
    let back = budi.act(restores(rani.id)).await;
    let mut copy = before;
    let mut live = rani.follow(&copy).await;
    copy.follow_to(&mut live, back).await;
    copy.must_match(rani).await;
    assert!(!copy.has(Scope::Conversation { id: keuangan }));
    assert!(!members(&copy, umum).contains(&rani.id));
    budi.act(restores(dewi.id)).await;
    assert_eq!(members(&dewi.copy().await, keuangan), [dewi.id]);
    // Twice is nothing.
    let seq = budi.act(restores(dewi.id)).await;
    assert_eq!(budi.act(restores(dewi.id)).await, seq);
}

/// What two owners do at once, the first command by the first one.
type Pair = fn(&Person, &Person) -> [Command; 2];

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_last_owner_stays(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let unavailable = refused(UNAVAILABLE);
    for command in [gives(rani.id, Access::Admin), deactivates(rani.id)] {
        assert_eq!(rani.try_to(command).await, unavailable);
    }
    let owners = "SELECT count(*) FROM members m WHERE access = 'owner' AND is_active
        AND EXISTS (SELECT 1 FROM members WHERE workspace_id = m.workspace_id AND name = 'Budi')";
    // Two owners at once: each lowers or removes the other, or both go.
    let pairs: [Pair; 4] = [
        |one, two| [gives(two.id, Access::Member), gives(one.id, Access::Member)],
        |one, two| [deactivates(two.id), deactivates(one.id)],
        |one, two| [gives(one.id, Access::Guest), gives(two.id, Access::Guest)],
        |one, two| [deactivates(one.id), deactivates(two.id)],
    ];
    for pair in pairs {
        world
            .run(
                "UPDATE members SET access = 'owner', is_active = true
            WHERE name IN ('Rani', 'Dewi')",
            )
            .await;
        assert_eq!(world.number(owners).await, 2);
        let [one, two] = pair(rani, dewi).map(|it| batch(vec![it]));
        // Both are past the door and wait for the same lock.
        let held = world.hold().await;
        let both = async { tokio::join!(rani.post(&one), dewi.post(&two)) };
        let free = async {
            world.wait_for_blocked(2).await;
            held.rollback().await.unwrap();
        };
        let ((first, second), ()) = tokio::join!(both, free);
        let done = [&first, &second].map(|(_, body)| body.contains("accepted"));
        assert_eq!(
            done.iter().filter(|it| **it).count(),
            1,
            "{first:?} {second:?}"
        );
        assert_eq!(world.number(owners).await, 1);
    }
}
