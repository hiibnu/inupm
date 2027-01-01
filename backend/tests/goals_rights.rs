//! Everybody but guests sees goals, and a guest is never told that there are
//! any. Sections 95 and 96 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{device::known, goals::*, inbox::*, mailbox::address, *};
use inupm_protocol::{
    Access, Capability, Command, GoalStatus, InboxReason, InboxSource, InvitationKey, Invite,
    Invited, Language, Outcome, Scope, http,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn tells_nothing(texts: &[String], ids: &[u64]) {
    for text in texts {
        // The one name that everyone may know.
        let text = text.replace("shared_goals", "").to_lowercase();
        let ids = ids.iter().map(u64::to_string);
        let words = ["rahasia", "goal", "check_in"].map(str::to_owned);
        for secret in words.into_iter().chain(ids) {
            assert!(!text.contains(&secret), "{secret} in {text}");
        }
    }
}

async fn raw_snapshot(person: &Person) -> String {
    let (status, text) = person.get(&http::snapshot(person.workspace)).await;
    assert_eq!(status, 200);
    text
}

/// The same answer to everything, whether it is there or not.
async fn can_do_nothing(person: &Person, commands: Vec<Command>) {
    for command in commands {
        person.refused(command, UNAVAILABLE).await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_guest_learns_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    // The guest sees the project, and is the owner of a task that counts.
    world.link(umum, gudang).await;
    let task = new_task(gudang, "Rak", budi.id);
    let (task, create) = (task.id, Command::CreateTask(task));
    rani.act(create).await;
    world.make_guest(budi).await;
    let (mut copy, mut live) = budi.inbox().await;
    let (mut other, mut elsewhere) = sari.inbox().await;
    let (mut known, mut watching) = dewi.inbox().await;
    assert!(copy.task(task).is_some());
    let (before, was) = (copy.clone(), copy.counts());

    let results = [counted("Rahasia-hasil"), shared("Rahasia-bagian")];
    let mut new = plan_goal(rani.id, &results);
    new.projects = vec![gudang];
    rani.act(creates_goal(&new)).await;
    let gone = rani.begin_goal(dewi.id, &[shared("Rahasia")]).await;
    dewi.act(links_task(new.id, task, true)).await;
    let said = dewi.check_in(new.id, &[(results[0].id, 1_234)]).await;
    let unsaid = dewi.check_in(new.id, &[]).await;
    let on_gone = dewi.check_in(gone, &[]).await;
    dewi.do_all(vec![
        unsays(unsaid),
        says_again(unsaid),
        unsays(unsaid),
        names_goal(new.id, "Rahasia kedua"),
        deletes_goal(new.id),
        restores_goal(new.id),
        deletes_goal(gone),
    ])
    .await;
    let seq = rani.say_seq(umum).await;
    copy.follow_to(&mut live, seq).await;
    known.follow_to(&mut watching, seq).await;
    let seq = sari.say_seq(sari.channel("umum").await).await;
    other.follow_to(&mut elsewhere, seq).await;

    // Those who may read it do.
    known.must_match(dewi).await;
    assert_eq!(known.goal(new.id).unwrap().title, "Rahasia kedua");
    assert!(watching.heard.contains("Rahasia-catatan"));

    // The guest, live, after an absence, and anew.
    copy.must_match(budi).await;
    let mut late = before.clone();
    let mut again = budi.follow(&before).await;
    late.follow_to(&mut again, copy.cursor).await;
    assert_eq!(late.records, copy.records);
    let mut anew = budi.copy().await;
    let mut loading = budi.follow(&anew).await;
    for filter in LISTS {
        whole(&mut anew, &mut loading, filter).await;
    }
    let texts = [
        live.heard.clone(),
        again.heard.clone(),
        loading.heard.clone(),
        elsewhere.heard.clone(),
        raw_snapshot(budi).await,
        // Sari has goals as well, but none.
        raw_snapshot(sari)
            .await
            .replace("{\"scope\":\"goals\",\"records\":[]}", ""),
    ];
    let ids = [
        new.id.get(),
        gone.get(),
        results[0].id.get(),
        results[1].id.get(),
        said.get(),
        unsaid.get(),
        on_gone.get(),
    ];
    tells_nothing(&texts, &ids);
    assert_eq!(copy.counts(), was);
    let scopes = budi.snapshot().await.scopes;
    assert!(scopes.iter().all(|it| it.scope != Scope::Goals));
    let items = "SELECT count(*) FROM inbox_items i JOIN members m
        ON m.workspace_id = i.workspace_id AND m.id = i.member_id
        WHERE i.reason = 'check_in' AND m.access = 'guest'";
    assert_eq!(world.number(items).await, 0);

    // Nor by asking for it, whatever is asked and whether it is there. Someone
    // in another company is told the same about one of this company.
    let was = world.goal_rows().await;
    for (goal, check_in) in [
        (new.id, said),
        (new.id, unsaid),
        (gone, on_gone),
        (goal_id(), check_in_id()),
    ] {
        let all = every_goal_command(goal, results[0].id, check_in, task);
        can_do_nothing(budi, all.clone()).await;
        can_do_nothing(sari, all).await;
    }
    let mut wrong = plan_goal(budi.id, &[]);
    let mut wrong_status = checks_in(check_in_id(), new.id, &[]);
    if let Command::CheckInGoal { status, .. } = &mut wrong_status {
        *status = GoalStatus::Unknown;
    }
    let mut commands = vec![
        creates_goal(&plan_goal(rani.id, &[counted("Satu")])),
        creates_goal(&new),
        creates_goal(&wrong),
        wrong_status,
        names_goal(new.id, ""),
    ];
    wrong.title.clear();
    commands.push(creates_goal(&wrong));
    can_do_nothing(budi, commands).await;
    // An inbox has nothing about one either, and says so of everything.
    for goal in [new.id, goal_id()] {
        let up_to = budi.snapshot().await.seq;
        budi.act(reads(about_goal(goal), up_to)).await;
    }
    assert_eq!(world.goal_rows().await, was);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_is_not_there_has_one_answer(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, sari) = (&world.rani, &world.dewi, &world.sari);
    let task = rani.plan(rani.project("Gudang").await, "Rak").await;
    let result = counted("Hasil");
    let theirs = sari.begin_goal(sari.id, &[counted("Hasil")]).await;
    let their_check_in = sari.check_in(theirs, &[]).await;
    let gone = rani
        .begin_goal(rani.id, std::slice::from_ref(&result))
        .await;
    let on_gone = dewi.check_in(gone, &[]).await;
    let other = dewi.check_in(gone, &[]).await;
    dewi.act(unsays(other)).await;
    rani.act(deletes_goal(gone)).await;
    let was = world.goal_rows().await;
    for (goal, check_in) in [(theirs, their_check_in), (goal_id(), check_in_id())] {
        can_do_nothing(dewi, every_goal_command(goal, result.id, check_in, task)).await;
    }
    for check_in in [on_gone, other] {
        let mut all = every_goal_command(gone, result.id, check_in, task);
        let back = all.pop();
        assert_eq!(back, Some(restores_goal(gone)));
        // Deleted already, so there is nothing to do.
        dewi.act(all.pop().unwrap()).await;
        can_do_nothing(dewi, all).await;
    }
    assert_eq!(world.goal_rows().await, was);

    // A number that is taken, also by something deleted.
    let living = dewi.begin_goal(dewi.id, &[counted("Hasil")]).await;
    let said = rani.check_in(living, &[]).await;
    let was = world.goal_rows().await;
    for id in [gone, living] {
        let mut new = plan_goal(dewi.id, &[counted("Hasil")]);
        new.id = id;
        dewi.refused(creates_goal(&new), UNAVAILABLE).await;
    }
    for id in [said, on_gone, other] {
        dewi.refused(checks_in(id, living, &[]), UNAVAILABLE).await;
    }
    // Only whoever said it takes it back, whatever they are here.
    for command in [unsays(said), says_again(said)] {
        dewi.refused(command, UNAVAILABLE).await;
    }
    let own = dewi.check_in(living, &[]).await;
    for command in [unsays(own), says_again(own)] {
        rani.refused(command, UNAVAILABLE).await;
    }
    dewi.act(unsays(own)).await;
    rani.refused(says_again(own), UNAVAILABLE).await;
    dewi.act(says_again(own)).await;
    assert!(world.goal_rows().await > was);

    // Another company can have the same numbers.
    let mut same = plan_goal(sari.id, std::slice::from_ref(&result));
    same.id = gone;
    sari.act(creates_goal(&same)).await;
    sari.act(checks_in(said, gone, &[(result.id, 5)])).await;
    dewi.act(names_goal(living, "Punya kami")).await;
    assert_eq!(sari.reads_goal(gone).await, same);
    assert!(dewi.copy().await.goal(gone).is_none());
    rani.act(restores_goal(gone)).await;
    assert_eq!(rani.reads_check_in(said).await.goal, living);
    sari.act(deletes_goal(gone)).await;
    assert_eq!(rani.reads_goal(gone).await.id, gone);
}

/// Someone whose sight comes and goes, with one application that listens, one
/// that slept since the beginning, and a new one each time.
struct Changing<'a> {
    world: &'a World,
    person: &'a Person,
    copy: Copy,
    live: Option<Live>,
    first: Copy,
    last: Copy,
}

impl Changing<'_> {
    /// What the listening application was told since the last time.
    async fn now(&mut self) -> String {
        let seq = self.world.rani.snapshot().await.seq;
        let was_open = self.live.is_some();
        let mut live = match self.live.take() {
            Some(live) => live,
            None => self.person.follow(&self.copy).await,
        };
        self.copy.follow_to(&mut live, seq).await;
        self.copy.must_match(self.person).await;
        let heard = std::mem::take(&mut live.heard);
        self.live = Some(live);
        for asleep in [&self.first, &self.last] {
            let mut late = asleep.clone();
            let mut live = self.person.follow(&late).await;
            late.follow_to(&mut live, seq).await;
            late.must_match(self.person).await;
        }
        self.last = self.copy.clone();
        assert!(was_open || !heard.is_empty());
        heard
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn sight_comes_and_goes(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let result = counted("Rahasia-hasil");
    let goal = rani
        .begin_goal(budi.id, std::slice::from_ref(&result))
        .await;
    let first = dewi.check_in(goal, &[(result.id, 1_000)]).await;
    let (copy, live) = budi.inbox().await;
    assert_eq!(copy.items_of_goal(goal).len(), 1);
    assert_eq!(copy.counts().all.unread, 1);
    let mut theirs = Changing {
        world: &world,
        person: budi,
        first: copy.clone(),
        last: copy.clone(),
        copy,
        live: Some(live),
    };
    for turn in 0..2 {
        rani.act(gives(budi.id, Access::Guest)).await;
        theirs.now().await;
        assert!(!theirs.copy.has(Scope::Goals));
        assert_eq!(theirs.copy.goals().count(), 0);
        assert_eq!(theirs.copy.items_of_goal(goal), Vec::<&_>::new());
        assert_eq!(theirs.copy.counts().all.rows, 0);
        // Nothing of what happens meanwhile, although the goal is still theirs.
        let meanwhile = dewi.check_in(goal, &[(result.id, 2_000)]).await;
        let extra = dewi.begin_goal(dewi.id, &[counted("Rahasia-lain")]).await;
        dewi.act(names_goal(goal, &format!("Rahasia {turn}"))).await;
        rani.say(umum, "Halo").await;
        let heard = theirs.now().await;
        tells_nothing(&[heard], &[goal.get(), meanwhile.get(), extra.get()]);
        assert_eq!(rani.reads_goal(goal).await.owner, budi.id);

        rani.act(gives(budi.id, Access::Member)).await;
        theirs.now().await;
        assert_eq!(
            theirs.copy.goal(goal).unwrap().title,
            format!("Rahasia {turn}")
        );
        assert_eq!(theirs.copy.goals().count(), 2 + turn);
        assert_eq!(theirs.copy.stands(goal, result.id), Some(2_000));
        // The item of before is there again. Of what a guest missed there is none.
        let (anew, _) = budi.inbox().await;
        let items = anew.items_of_goal(goal);
        assert_eq!(items.len(), 1 + turn);
        assert!(!items.iter().any(
            |it| matches!(it.source, InboxSource::CheckIn { check_in, .. } if check_in == meanwhile)
        ));
        assert_eq!(anew.counts().all.rows, 1);

        rani.act(Command::DeactivateMember { member: budi.id })
            .await;
        // The connection ends by itself.
        theirs.live = None;
        let missed = dewi.check_in(goal, &[(result.id, 3_000)]).await;
        rani.act(Command::RestoreMember { member: budi.id }).await;
        theirs.now().await;
        assert!(theirs.copy.check_in(missed).is_some());
        // With everyone else again.
        dewi.check_in(goal, &[]).await;
        let heard = theirs.now().await;
        assert!(heard.contains("Rahasia-catatan"));
        let items = theirs.copy.items_of_goal(goal);
        assert!(items.iter().all(|it| it.reason == InboxReason::CheckIn));
    }
    assert!(theirs.copy.check_in(first).is_some());
}

/// A role that changes in the same batch as something about a goal, before or
/// after it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn both_at_the_same_time(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let goal = rani.begin_goal(budi.id, &[counted("Hasil")]).await;
    let kept = rani.check_in(goal, &[]).await;
    let (mut copy, mut live) = budi.inbox().await;
    let mut asleep = copy.clone();
    for is_first in [true, false] {
        let extra = plan_goal(rani.id, &[counted("Hasil")]);
        for (to, command) in [
            (Access::Guest, unsays(kept)),
            (Access::Member, says_again(kept)),
            (Access::Guest, deletes_goal(goal)),
            (Access::Member, restores_goal(goal)),
            (Access::Guest, creates_goal(&extra)),
            (Access::Member, names_goal(goal, &fresh().to_string())),
        ] {
            let mut both = vec![gives(budi.id, to), command];
            if !is_first {
                both.reverse();
            }
            let sent = batch(both);
            let answer = rani.send(&sent).await;
            assert_eq!(answer.outcome, Outcome::Accepted, "{sent:?}");
            copy.follow_to(&mut live, answer.seq).await;
            copy.must_match(budi).await;
            let mut late = budi.follow(&asleep).await;
            asleep.follow_to(&mut late, answer.seq).await;
            asleep.must_match(budi).await;
            assert_eq!(copy.has(Scope::Goals), to == Access::Member);
            let is_told =
                [&live.heard, &late.heard].map(|it| it.contains(&extra.id.get().to_string()));
            assert_eq!(is_told, [copy.goal(extra.id).is_some(); 2]);
        }
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_comes_later_sees_all_or_nothing(pool: PgPool) {
    // No mail goes out, and none is needed.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let smtp = format!("smtp://{}", free.local_addr().unwrap());
    drop(free);
    let world = World::with(pool, &[("INUPM_SMTP_URL", &smtp)]).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let result = counted("Rahasia-hasil");
    let goal = rani
        .begin_goal(rani.id, std::slice::from_ref(&result))
        .await;
    let said = rani.check_in(goal, &[(result.id, 7)]).await;

    let device = known(&world, &address("tono")).await;
    let key = rani.link_token().await;
    let tono = device.person(&device.join(key, "Tono").await.unwrap());
    let (mut copy, mut live) = tono.inbox().await;
    assert_eq!(copy.stands(goal, result.id), Some(7));
    assert_eq!(copy.goal(goal), rani.copy().await.goal(goal));
    assert_eq!(copy.check_in(said).unwrap().by, rani.id);
    // One like any other: they take part, and get what is said.
    let own = tono.check_in(goal, &[]).await;
    rani.check_in(goal, &[]).await;
    let seq = rani.act(owned_by(goal, tono.id)).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(&tono).await;
    assert!(copy.check_in(own).is_some());
    assert_eq!(copy.items_of_goal(goal).len(), 1);

    let email = address("tamu");
    let invite = Invite {
        emails: vec![email.clone()],
        access: Access::Guest,
        channel: Some(umum),
        language: Language::Id,
    };
    let invited = rani.invite(&invite).await;
    assert!(matches!(invited, Ok(Invited::Sent(_))), "{invited:?}");
    let device = known(&world, &email).await;
    let found = device.session().await.unwrap().invitations;
    let key = InvitationKey::Id {
        id: found[0].id.unwrap(),
    };
    let guest = device.person(&device.join(key, "Tamu").await.unwrap());
    let (mut copy, mut live) = guest.inbox().await;
    rani.check_in(goal, &[]).await;
    let seq = rani.say_seq(umum).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(&guest).await;
    tells_nothing(
        &[live.heard.clone(), raw_snapshot(&guest).await],
        &[goal.get(), said.get(), result.id.get()],
    );
    guest.refused(names_goal(goal, "Lain"), UNAVAILABLE).await;
    rani.refused(owned_by(goal, guest.id), UNAVAILABLE).await;
    // Both are told that this server has them, because the name says nothing
    // about whether there are any.
    for person in [&tono, &guest] {
        let snapshot = person.copy().await;
        let mut live = person.open(snapshot.epoch, snapshot.cursor).await;
        let known = live.hello().await.capabilities;
        assert!(known.contains(&Capability::Goals));
    }
}
