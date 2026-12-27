//! What a member sets up for themselves, with two devices.
#![cfg(debug_assertions)]

mod common;

use common::{own::*, work::*, *};
use inupm_protocol::{
    Attention, ChatChoice, Command, ConversationId, Kept, KeptSection, MinuteOfDay, Outcome,
    QuietHours, RefusalReason, RowOrder, SectionId, Settings, Shelf, ShelfOrder, ViewId, ViewPlace,
    limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn places(section: SectionId, after: Option<SectionId>) -> Command {
    Command::PlaceSection { section, after }
}

fn names(section: SectionId, name: &str) -> Command {
    let name = name.to_owned();
    Command::RenameSection { section, name }
}

fn attends(conversation: ConversationId, to: Attention) -> Command {
    Command::SetAttention {
        conversation,
        to,
        muted_until: None,
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn one_device_sorts_the_sidebar_and_the_other_follows(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let other = rani.make_channel("rencana", false, &[]).await;
    let mut copy = rani.copy().await;
    let mut live = rani.follow(&copy).await;
    let seq = rani.act(stars(umum, true)).await;
    assert_eq!(rani.act(stars(umum, true)).await, seq);
    let clients = rani.make_section("Klien").await;
    let team = rani.make_section(" Tim ").await;
    let third = rani.make_section("Arsip").await;
    // One that is there already, whatever its capitals, also for the rest of
    // the batch.
    let id = section_id();
    let answer = rani
        .send(&batch(vec![
            creates_section(id, "KLIEN"),
            puts(umum, Some(id)),
        ]))
        .await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    assert_eq!(
        (
            answer.replaced_sections[0].from,
            answer.replaced_sections[0].to
        ),
        (id, clients)
    );
    rani.act(places(third, None)).await;
    rani.act(places(clients, Some(team))).await;
    let mut seq = rani.act(puts(other, Some(clients))).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.sections(), ["Arsip", "Tim", "Klien"]);
    let choice = *copy.choice(umum).unwrap();
    assert!(choice.is_starred && choice.section == Some(clients));

    rani.refused(names(team, "klien"), TAKEN).await;
    rani.refused(names(team, " "), INVALID).await;
    rani.refused(names(team, &"a".repeat(limits::SECTION_NAME + 1)), INVALID)
        .await;
    rani.act(names(team, "TIM")).await;
    // Its conversations stand with their kind, and come back with it.
    let delete = Command::DeleteSection { section: clients };
    seq = rani.act(delete.clone()).await;
    assert_eq!(rani.act(delete).await, seq);
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.sections(), ["Arsip", "TIM"]);
    assert_eq!(copy.choice(umum).unwrap().section, None);
    assert!(copy.choice(other).is_none());
    copy.must_match(rani).await;
    rani.refused(puts(other, Some(clients)), UNAVAILABLE).await;
    // After a deleted one is a place as well.
    rani.act(places(third, Some(clients))).await;
    let restore = Command::RestoreSection { section: clients };
    seq = rani.act(restore.clone()).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.sections(), ["TIM", "Klien", "Arsip"]);
    assert_eq!(copy.choice(other).unwrap().section, Some(clients));
    // Its name is taken by now, so its conversations join that one.
    rani.act(Command::DeleteSection { section: clients }).await;
    let new = rani.make_section("klien").await;
    let answer = rani.send(&batch(vec![restore])).await;
    assert_eq!(
        (
            answer.replaced_sections[0].from,
            answer.replaced_sections[0].to
        ),
        (clients, new)
    );
    copy.follow_to(&mut live, answer.seq).await;
    assert_eq!(copy.choice(other).unwrap().section, Some(new));
    copy.must_match(rani).await;

    // Someone who lost the place loses what they said about it, and gets it back.
    let private = rani.make_channel("rahasia", true, &[dewi.id]).await;
    dewi.act(stars(private, true)).await;
    let mut hers = dewi.copy().await;
    let mut to_dewi = dewi.follow(&hers).await;
    let seq = rani.act(removes(private, dewi.id)).await;
    hers.follow_to(&mut to_dewi, seq).await;
    assert!(hers.choice(private).is_none());
    dewi.refused(stars(private, false), UNAVAILABLE).await;
    let seq = rani.act(adds(private, dewi.id)).await;
    hers.follow_to(&mut to_dewi, seq).await;
    assert!(hers.choice(private).unwrap().is_starred);
    hers.must_match(dewi).await;

    let has = rani.copy().await.sections().len();
    let more = (has..limits::SECTIONS).map(|n| creates_section(section_id(), &format!("B{n}")));
    rani.send(&batch(more.collect())).await;
    let one_more = creates_section(section_id(), "Lebih");
    rani.refused(one_more, FULL).await;
    rani.act(creates_section(section_id(), "tim")).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_level_belongs_to_whoever_is_in_the_conversation(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let place = rani.make_channel("rencana", false, &[]).await;
    let until = ahead(DAY);
    rani.act(Command::SetAttention {
        conversation: place,
        to: Attention::Mentions,
        muted_until: Some(until),
    })
    .await;
    let choice = *rani.copy().await.choice(place).unwrap();
    assert_eq!(
        (choice.attention, choice.muted_until),
        (Attention::Mentions, Some(until))
    );
    // Seen, but not joined.
    budi.refused(attends(place, Attention::Nothing), UNAVAILABLE)
        .await;
    budi.act(stars(place, true)).await;
    // As in the beginning is no record.
    rani.act(attends(place, Attention::All)).await;
    assert!(rani.copy().await.choice(place).is_none());
    rani.act(removes(place, rani.id)).await;
    rani.refused(attends(place, Attention::Nothing), UNAVAILABLE)
        .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_devices_sort_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let mut places_ = Vec::new();
    for nth in 0..6 {
        places_.push(rani.make_channel(&format!("k{nth}"), false, &[]).await);
    }
    let [a, b, c, d, e, f]: [_; 6] = places_.try_into().unwrap();
    let orders = |rows: &[ConversationId]| Command::OrderRows {
        rows: rows.to_vec(),
    };
    for _ in 0..5 {
        // Different shelves: both keep theirs.
        at_once(&world, (rani, orders(&[b, a])), (rani, orders(&[d, c]))).await;
        let rows = rani.copy().await.settings().rows;
        let at = |id| rows.iter().position(|it| *it == id).unwrap();
        assert!(at(b) < at(a) && at(d) < at(c));
        // The same shelf: the later one wins, and what only the other knew
        // stands before.
        let [one, two] = at_once(&world, (rani, orders(&[e, f, a])), (rani, orders(&[a, e]))).await;
        let rows = rani.copy().await.settings().rows;
        let end: &[_] = if one.seq < two.seq {
            &[f, a, e]
        } else {
            &[e, f, a]
        };
        assert!(rows.ends_with(end), "{rows:?}");
        rani.act(orders(&[a, b, c, d, e, f])).await;

        // Two devices make the same section, each with its own ID.
        let make = || creates_section(section_id(), "Klien");
        let answers = at_once(&world, (rani, make()), (rani, make())).await;
        assert_eq!(accepted(&answers), 2);
        let replaced: Vec<_> = answers
            .iter()
            .flat_map(|it| &it.replaced_sections)
            .collect();
        let copy = rani.copy().await;
        assert_eq!((copy.sections(), replaced.len()), (vec!["Klien"], 1));
        let known = replaced[0].to;
        let other = rani.make_section("Lain").await;
        let third = rani.make_section("Tiga").await;
        // Two move sections at once: all are still there, in one order.
        let both = [places(third, None), places(known, Some(other))];
        let [first, second] = both.clone();
        at_once(&world, (rani, first), (rani, second)).await;
        assert_eq!(rani.copy().await.sections(), ["Tiga", "Lain", "Klien"]);
        // One renames what the other deletes.
        let delete = Command::DeleteSection { section: other };
        let answers = at_once(&world, (rani, names(other, "Baru")), (rani, delete)).await;
        assert!(matches!(answers[1].outcome, Outcome::Accepted));
        for section in [known, third] {
            rani.act(Command::DeleteSection { section }).await;
        }
        assert_eq!(rani.copy().await.sections(), [""; 0]);
    }
    let same = orders(&[a, a]);
    rani.refused(same, INVALID).await;
    rani.refused(orders(&[]), INVALID).await;
    let seq = rani.act(orders(&[conversation_id()])).await;
    assert_eq!(rani.snapshot().await.seq, seq);
    let sorts = |shelf, order| Command::SortShelf { shelf, order };
    rani.act(sorts(Shelf::Chats, RowOrder::Name)).await;
    let section = rani.make_section("Klien").await;
    let shelf = Shelf::Section { id: section };
    rani.act(sorts(shelf, RowOrder::Recent)).await;
    rani.act(sorts(Shelf::Chats, RowOrder::Manual)).await;
    let order = RowOrder::Recent;
    assert_eq!(
        rani.copy().await.settings().orders,
        [ShelfOrder { shelf, order }]
    );
    rani.refused(sorts(Shelf::Unknown, order), UNSUPPORTED)
        .await;
    let missing = Shelf::Section { id: section_id() };
    rani.refused(sorts(missing, order), UNAVAILABLE).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_view_has_a_name_of_its_own_in_its_place(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let umum = rani.channel("umum").await;
    let place = ViewPlace::Project { id: gudang };
    let mut copy = rani.copy().await;
    let mut live = rani.follow(&copy).await;
    let views = [
        new_view(place, "Mendesak"),
        new_view(place, "mendesak"),
        new_view(ViewPlace::Channel { id: umum }, "Mendesak"),
        new_view(ViewPlace::Mine, "Mendesak"),
    ];
    for view in &views {
        rani.act(Command::SaveView(view.clone())).await;
    }
    let [first, second, ..] = views.each_ref().map(|it| it.id);
    let rename = |view: ViewId, name: &str| Command::RenameView {
        view,
        name: name.to_owned(),
    };
    let set_up = |view: ViewId, setup: &str| Command::ChangeView {
        view,
        setup: setup.to_owned(),
    };
    rani.act(set_up(first, "daftar")).await;
    let seq = rani.act(set_up(first, "daftar")).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.view(second).unwrap().name, "mendesak 2");
    assert_eq!(copy.view(views[2].id).unwrap().name, "Mendesak");
    assert_eq!(copy.view(first).unwrap().setup, "daftar");
    rani.refused(set_up(first, ""), INVALID).await;
    rani.refused(set_up(first, &"a".repeat(limits::VIEW_SETUP + 1)), INVALID)
        .await;
    rani.act(rename(second, "Mendesak")).await;
    // Restored after its name was given away.
    let view = first;
    rani.act(Command::DeleteView { view }).await;
    let seq = rani.act(Command::DeleteView { view }).await;
    assert_eq!(rani.snapshot().await.seq, seq);
    rani.refused(rename(first, "Baru"), UNAVAILABLE).await;
    rani.refused(set_up(first, "x"), UNAVAILABLE).await;
    rani.act(rename(second, "MENDESAK")).await;
    let seq = rani.act(Command::RestoreView { view }).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.view(first).unwrap().name, "Mendesak 2");
    copy.must_match(rani).await;

    rani.refused(Command::SaveView(views[0].clone()), UNAVAILABLE)
        .await;
    let nowhere = new_view(ViewPlace::Unknown, "Ke mana");
    rani.refused(Command::SaveView(nowhere), UNSUPPORTED).await;
    let more = (4..limits::VIEWS).map(|_| Command::SaveView(new_view(ViewPlace::Mine, "Sama")));
    let answer = rani.send(&batch(more.collect())).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    let one_more = Command::SaveView(new_view(ViewPlace::Mine, "Sama"));
    rani.refused(one_more, FULL).await;
    let different = "SELECT count(DISTINCT name) FROM saved_views WHERE name LIKE 'Sama%'";
    assert_eq!(world.number(different).await, 196);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_devices_bring_what_they_kept(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let other = rani.make_channel("rencana", false, &[]).await;
    let seen_only = world.dewi.make_channel("dewi", false, &[]).await;
    let hidden = world.dewi.make_channel("rahasia", true, &[]).await;
    let section = |name: &str| KeptSection {
        id: section_id(),
        name: name.to_owned(),
    };
    let choice = |conversation, section: &KeptSection| ChatChoice {
        conversation,
        is_starred: false,
        section: Some(section.id),
        attention: Attention::Nothing,
        muted_until: None,
    };
    let clock = |it| MinuteOfDay::try_from(it).unwrap();
    let hours = QuietHours {
        days: 31,
        from: clock(18 * 60),
        to: clock(7 * 60),
    };
    let (clients, team) = (section("Klien"), section("Tim"));
    let view = new_view(ViewPlace::Mine, "Mendesak");
    let first = Kept {
        sections: vec![clients.clone(), team.clone(), section("")],
        choices: vec![
            choice(umum, &clients),
            choice(seen_only, &team),
            choice(hidden, &team),
        ],
        views: vec![
            view.clone(),
            new_view(ViewPlace::Channel { id: hidden }, "Tidak"),
        ],
        settings: Settings {
            keywords: vec!["rak".to_owned(), " ".to_owned()],
            quiet_until: Some(ahead(DAY)),
            quiet_hours: Some(hours),
            skipped_until: None,
            rows: vec![other, hidden, umum],
            orders: vec![ShelfOrder {
                shelf: Shelf::Section { id: team.id },
                order: RowOrder::Name,
            }],
        },
    };
    let sent = batch(vec![Command::TakeOver(first.clone())]);
    let answer = rani.send(&sent).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    assert_eq!(rani.send(&sent).await, answer);
    let clients_there = clients.id;

    let mut copy = rani.copy().await;
    let mut live = rani.follow(&copy).await;
    let (clients, more) = (section("klien"), section("Arsip"));
    let mut same_view = view.clone();
    same_view.id = view_id();
    let mut new = new_view(ViewPlace::Mine, "Mendesak");
    new.setup = "lain".to_owned();
    let second = Kept {
        sections: vec![clients.clone(), more.clone()],
        choices: vec![choice(umum, &more), choice(other, &clients)],
        views: vec![same_view, new.clone()],
        settings: Settings {
            keywords: vec!["RAK".to_owned(), "palet".to_owned()],
            quiet_hours: Some(QuietHours { days: 1, ..hours }),
            rows: vec![umum],
            ..Settings::default()
        },
    };
    let answer = rani.send(&batch(vec![Command::TakeOver(second)])).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    assert_eq!(answer.replaced_sections[0].to, clients_there);
    copy.follow_to(&mut live, answer.seq).await;
    copy.must_match(rani).await;
    assert_eq!(copy.sections(), ["Klien", "Tim", "Arsip"]);
    assert_eq!(copy.choice(umum).unwrap().section, Some(clients_there));
    assert_eq!(copy.choice(other).unwrap().section, Some(clients_there));
    // They see it but are not in it, so it has no level.
    assert_eq!(copy.choice(seen_only).unwrap().attention, Attention::All);
    assert!(copy.choice(hidden).is_none());
    assert_eq!(copy.view(view.id).unwrap().name, "Mendesak");
    assert_eq!(copy.view(new.id).unwrap().name, "Mendesak 2");
    let settings = copy.settings();
    assert_eq!(settings.keywords, ["rak", "palet"]);
    assert_eq!(
        (settings.quiet_until, settings.quiet_hours),
        (None, Some(hours))
    );
    assert_eq!(settings.rows, [other, umum]);
    assert_eq!(settings.orders.len(), 1);
    // Nothing of the member who may see less.
    assert_eq!(world.number("SELECT count(*) FROM saved_views").await, 2);
    let too_many = Kept {
        views: vec![view; limits::KEPT_VIEWS + 1],
        ..Kept::default()
    };
    rani.refused(Command::TakeOver(too_many), INVALID).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_is_about_a_lost_place_goes_after_a_while(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let private = rani.make_channel("rahasia", true, &[dewi.id]).await;
    let kept = rani.make_channel("tetap", true, &[dewi.id]).await;
    let root = rani.say(private, "Tanya").await;
    let thread = inupm_protocol::DraftPlace::Thread { id: root };
    for place in [private, kept] {
        dewi.act(stars(place, true)).await;
        let view = new_view(ViewPlace::Channel { id: place }, "Mendesak");
        dewi.act(Command::SaveView(view)).await;
        dewi.act(drafts(in_chat(place), "Belum jadi", None)).await;
    }
    dewi.act(drafts(thread, "Belum jadi", None)).await;
    let mine = new_view(ViewPlace::Mine, "Punyaku");
    dewi.act(Command::SaveView(mine)).await;
    let section = dewi.make_section("Klien").await;
    dewi.act(Command::DeleteSection { section }).await;
    rani.act(removes(private, dewi.id)).await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let of = |copy: &Copy| {
        let own = copy.records.values().filter(|it| {
            matches!(
                it.key(),
                inupm_protocol::RecordKey::Draft { .. }
                    | inupm_protocol::RecordKey::SavedView { .. }
            )
        });
        own.count()
    };
    assert_eq!(of(&copy), 6);
    let unseen = "SELECT (SELECT count(*) FROM chat_choices WHERE unseen_at IS NOT NULL)
        + (SELECT count(*) FROM saved_views WHERE unseen_at IS NOT NULL)
        + (SELECT count(*) FROM drafts WHERE unseen_at IS NOT NULL)";
    world.restart().await;
    world.until(unseen, 4).await;
    // Back in time.
    let rani = world.rani.clone();
    rani.act(adds(private, dewi.id)).await;
    world.restart().await;
    world.until(unseen, 0).await;
    let rani = world.rani.clone();
    rani.act(removes(private, dewi.id)).await;
    world.restart().await;
    world.until(unseen, 4).await;
    for table in [
        "UPDATE chat_choices SET unseen_at = now() - interval '31 days' WHERE unseen_at IS NOT NULL",
        "UPDATE saved_views SET unseen_at = now() - interval '31 days' WHERE unseen_at IS NOT NULL",
        "UPDATE drafts SET unseen_at = now() - interval '31 days' WHERE unseen_at IS NOT NULL",
        "UPDATE sections SET deleted_at = now() - interval '31 days'",
    ] {
        world.run(table).await;
    }
    drop(live);
    world.restart().await;
    world.until(unseen, 0).await;
    world.until("SELECT count(*) FROM sections", 0).await;
    let dewi = world.dewi.clone();
    live = dewi.follow(&copy).await;
    let seq = dewi.say_seq(kept).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(of(&copy), 3);
    copy.must_match(&dewi).await;
    assert!(copy.choice(kept).unwrap().is_starred);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_says_who_alone_has_to_do_with_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let own = rani.project("Pribadi").await;
    let task = rani.plan(gudang, "Rak").await;
    let mut copies = [rani.copy().await, dewi.copy().await];
    let mut lives = [rani.follow(&copies[0]).await, dewi.follow(&copies[1]).await];
    let private = dewi.make_channel("rahasia", true, &[rani.id]).await;
    let comment = rani.comment(task, "Catatan").await;
    let message = message_id();
    // Each says who may hide the task afterwards.
    let steps: Vec<(&Person, Command, bool)> = vec![
        (
            rani,
            Command::SaveMessage {
                message: rani.say(private, "x").await,
            },
            true,
        ),
        (dewi, likes(comment, true), false),
        (dewi, likes(comment, false), true),
        // The application sees helpers itself.
        (rani, helps(task, dewi.id, true), true),
        (rani, helps(task, dewi.id, false), true),
        (dewi, says(message, private, "Soal rak"), true),
        (dewi, links(message, Some(task)), false),
        (dewi, Command::DeleteMessage { message }, true),
        (dewi, Command::RestoreMessage { message }, false),
        (dewi, links(message, None), true),
    ];
    for (nth, (person, command, may)) in steps.into_iter().enumerate() {
        let seq = person.act(command).await;
        for (copy, live) in copies.iter_mut().zip(&mut lives) {
            copy.follow_to(live, seq).await;
        }
        let only = copies[0].task(task).unwrap().details.only;
        assert_eq!(only.is_some(), may, "step {nth}");
        assert!(only.is_none_or(|it| it == rani.id));
        assert_eq!(copies[1].task(task).unwrap().details.only, None);
        copies[0].must_match(rani).await;
        copies[1].must_match(dewi).await;
    }
    // It says what the command does.
    dewi.act(likes(comment, true)).await;
    let hides = moves(task, gudang, own);
    let refused = rani.try_to(hides.clone()).await;
    assert!(matches!(refused, Outcome::Refused(it) if it.reason != RefusalReason::Invalid));
    dewi.act(likes(comment, false)).await;
    rani.act(hides).await;
}
