//! People who are called together under one name.
#![cfg(debug_assertions)]

mod common;

use common::{own::*, work::*, *};
use inupm_protocol::{Command, MemberId, NewMessage, Outcome, Record, TeamId, limits};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn renames(team: TeamId, name: &str, only_if: Option<&str>) -> Command {
    Command::RenameTeam {
        team,
        name: name.to_owned(),
        only_if: only_if.map(str::to_owned),
    }
}

fn sets_member(team: TeamId, member: MemberId, is_in: bool) -> Command {
    Command::SetTeamMember {
        team,
        member,
        is_in,
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everyone_sees_a_team_that_anyone_makes(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let team = rani.make_team("gudang", &[budi.id, dewi.id]).await;
    // No role is needed for one that someone else made.
    dewi.act(renames(team, "logistik", Some("gudang"))).await;
    // An undo of a name that is not there any more is nothing.
    let seq = rani.act(renames(team, "lama", Some("gudang"))).await;
    assert_eq!(rani.act(sets_member(team, budi.id, true)).await, seq);
    let seq = rani.act(sets_member(team, budi.id, false)).await;
    copy.follow_to(&mut live, seq).await;
    let known = copy.team(team).unwrap();
    assert_eq!(
        (known.name.as_str(), &known.members),
        ("logistik", &vec![dewi.id])
    );
    let seq = rani.act(Command::DeleteTeam { team }).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.team(team).is_none());
    assert_eq!(dewi.act(Command::DeleteTeam { team }).await, seq);
    dewi.refused(renames(team, "lain", None), UNAVAILABLE).await;
    dewi.refused(sets_member(team, budi.id, true), UNAVAILABLE)
        .await;
    let other = dewi.make_team("logistik", &[]).await;
    dewi.refused(Command::RestoreTeam { team }, TAKEN).await;
    dewi.act(renames(other, "kantor", None)).await;
    dewi.refused(renames(other, "Kantor", None), INVALID).await;
    let seq = budi.act(Command::RestoreTeam { team }).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.team(team).unwrap().members, [dewi.id]);
    dewi.refused(renames(other, "logistik", None), TAKEN).await;

    // Someone who left stays in the row and cannot be put in anew.
    rani.act(Command::DeactivateMember { member: dewi.id })
        .await;
    rani.refused(sets_member(other, dewi.id, true), UNAVAILABLE)
        .await;
    assert_eq!(rani.copy().await.team(team).unwrap().members, [dewi.id]);
    rani.act(sets_member(team, dewi.id, false)).await;

    rani.act(Command::DeleteTeam { team }).await;
    world
        .sql(
            "UPDATE teams SET deleted_at = now() - interval '31 days'
            WHERE workspace_id = $1 AND id = $2",
            team,
        )
        .await;
    rani.refused(Command::RestoreTeam { team }, UNAVAILABLE)
        .await;
    rani.copy().await.must_match(rani).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_team_has_a_possible_name_and_an_end(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let make = |name: &str, members: &[MemberId]| Command::CreateTeam(new_team(name, members));
    for name in [
        "", "Gudang", "dua kata", "kanal", "channel", "sini", "here", "@a",
    ] {
        rani.refused(make(name, &[]), INVALID).await;
    }
    rani.refused(make(&"a".repeat(limits::CHANNEL_NAME + 1), &[]), INVALID)
        .await;
    rani.refused(make("dewi", &[]), TAKEN).await;
    let twice = [rani.id, rani.id];
    rani.refused(make("dua", &twice), INVALID).await;
    let nobody = MemberId::new(999_999).unwrap();
    rani.refused(make("asing", &[nobody]), UNAVAILABLE).await;
    rani.refused(make("asing", &[world.sari.id]), UNAVAILABLE)
        .await;
    let team = rani.make_team("dua", &[rani.id]).await;
    let mut again = new_team("tiga", &[]);
    again.id = team;
    rani.refused(Command::CreateTeam(again), UNAVAILABLE).await;

    world
        .run("INSERT INTO accounts SELECT FROM generate_series(1, 500)")
        .await;
    world
        .run(
            "INSERT INTO members (workspace_id, id, account_id, name, access)
            OVERRIDING SYSTEM VALUE
            SELECT m.workspace_id, 100000 + a.nth, a.id, 'Orang ' || a.nth, 'member'
            FROM members m, (
                SELECT id, row_number() OVER (ORDER BY id DESC) AS nth FROM accounts
            ) a WHERE m.name = 'Rani' AND a.nth <= 500",
        )
        .await;
    let all: Vec<_> = (1..=500)
        .map(|n| MemberId::new(100_000 + n).unwrap())
        .collect();
    let full = rani.make_team("semuanya", &all).await;
    rani.refused(sets_member(full, rani.id, true), FULL).await;
    let seq = rani.act(sets_member(full, all[0], true)).await;
    assert_eq!(rani.snapshot().await.seq, seq);
    let many = (0..limits::TEAMS - 2).map(|n| make(&format!("tim-{n}"), &[]));
    let answer = rani.send(&batch(many.collect())).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    rani.refused(make("satu-lagi", &[]), FULL).await;
    rani.act(Command::DeleteTeam { team }).await;
    rani.act(make("satu-lagi", &[])).await;
    rani.refused(Command::RestoreTeam { team }, FULL).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_team_calls_whoever_is_there(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let place = rani.make_channel("rencana", false, &[dewi.id]).await;
    let team = rani.make_team("gudang", &[dewi.id, budi.id]).await;
    let follows = |copy: &Copy, root| {
        copy.records
            .values()
            .any(|it| matches!(it, Record::ThreadMark(it) if it.thread == root))
    };
    let root = rani.say(place, "Tolong @gudang").await;
    rani.reply(place, root).await;
    assert!(follows(&dewi.copy().await, root));
    assert!(!follows(&budi.copy().await, root));

    // Whoever joins the team while a message calls it is in it or is not.
    for _ in 0..5 {
        rani.act(sets_member(team, dewi.id, false)).await;
        let root = rani.say(place, "Siapa?").await;
        let calls = NewMessage {
            body: "Tolong @gudang".to_owned(),
            ..replies(message_id(), place, root)
        };
        let answers = at_once(
            &world,
            (rani, Command::SendMessage(calls)),
            (budi, sets_member(team, dewi.id, true)),
        )
        .await;
        assert_eq!(accepted(&answers), 2);
        let is_member = answers[1].seq < answers[0].seq;
        assert_eq!(follows(&dewi.copy().await, root), is_member);
    }

    // While it is called, someone leaves the team, and it goes for good.
    rani.act(Command::DeleteTeam { team }).await;
    let root = rani.say(place, "Tolong @gudang").await;
    rani.reply(place, root).await;
    assert!(!follows(&dewi.copy().await, root));

    // Two people change two members.
    rani.act(Command::RestoreTeam { team }).await;
    let answers = at_once(
        &world,
        (rani, sets_member(team, rani.id, true)),
        (dewi, sets_member(team, budi.id, false)),
    )
    .await;
    assert_eq!(accepted(&answers), 2);
    assert_eq!(
        rani.copy().await.team(team).unwrap().members,
        [dewi.id, rani.id]
    );
    // Two make the same one.
    let make = || Command::CreateTeam(new_team("kembar", &[]));
    let answers = at_once(&world, (rani, make()), (dewi, make())).await;
    assert_eq!(accepted(&answers), 1);
}
