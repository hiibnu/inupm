//! What someone tries who wants to know what others set up for themselves, or to
//! change it, or does everything twice.
#![cfg(debug_assertions)]

mod common;

use common::{own::*, work::*, *};
use inupm_protocol::{
    Attention, Command, ConversationId, DraftPlace, InboxItemId, InboxSubject, Kept, KeptSection,
    Load, MessageId, NewMessage, Outcome, ProjectId, RowOrder, SectionId, Seq, Shelf, TeamId,
    Timestamp, ViewId, ViewPlace,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// What the commands below are about.
#[derive(Clone, Copy)]
struct Things {
    conversation: ConversationId,
    section: SectionId,
    view: ViewId,
    planned: MessageId,
    team: TeamId,
    project: ProjectId,
}

impl Things {
    fn missing() -> Self {
        Self {
            conversation: conversation_id(),
            section: section_id(),
            view: view_id(),
            planned: message_id(),
            team: team_id(),
            project: project_id(),
        }
    }

    /// Everything that names one of them and nothing of whoever sends it.
    fn commands(&self) -> Vec<Command> {
        let Self {
            conversation,
            section,
            view,
            planned: message,
            team,
            project,
        } = *self;
        let text = |body: &str| body.to_owned();
        let own = inupm_protocol::MemberId::new(1).unwrap();
        vec![
            schedules(
                NewMessage::text(message_id(), conversation, "x"),
                ahead(DAY),
            ),
            Command::EditScheduled {
                message,
                body: text("x"),
            },
            Command::MoveScheduled {
                message,
                at: ahead(DAY),
            },
            sends_now(message),
            Command::DeleteScheduled { message },
            Command::RestoreScheduled { message },
            Command::RenameTeam {
                team,
                name: text("x"),
                only_if: None,
            },
            Command::SetTeamMember {
                team,
                member: own,
                is_in: true,
            },
            Command::DeleteTeam { team },
            Command::RestoreTeam { team },
            stars(conversation, true),
            Command::SetAttention {
                conversation,
                to: Attention::Nothing,
                muted_until: None,
            },
            puts(conversation, None),
            Command::RenameSection {
                section,
                name: text("x"),
            },
            Command::PlaceSection {
                section,
                after: None,
            },
            Command::DeleteSection { section },
            Command::RestoreSection { section },
            Command::SortShelf {
                shelf: Shelf::Section { id: section },
                order: RowOrder::Name,
            },
            Command::SaveView(new_view(ViewPlace::Channel { id: conversation }, "x")),
            Command::SaveView(new_view(ViewPlace::Project { id: project }, "x")),
            Command::RenameView {
                view,
                name: text("x"),
            },
            Command::ChangeView {
                view,
                setup: text("x"),
            },
            Command::DeleteView { view },
            Command::RestoreView { view },
            drafts(in_chat(conversation), "x", None),
        ]
    }
}

/// All in a place that only Rani is in.
async fn of_rani(world: &World) -> Things {
    let rani = &world.rani;
    let conversation = rani.make_channel("pribadi-rani", true, &[]).await;
    let section = rani.make_section("Bagian rahasia").await;
    rani.act(puts(conversation, Some(section))).await;
    let view = new_view(ViewPlace::Channel { id: conversation }, "Tampilan rahasia");
    rani.act(Command::SaveView(view.clone())).await;
    rani.act(drafts(in_chat(conversation), "Draf rahasia", None))
        .await;
    let project = rani.copy().await;
    let project = project.projects().find(|it| it.is_private).unwrap().id;
    Things {
        conversation,
        section,
        view: view.id,
        planned: rani.plan_words(conversation, "Nanti rahasia").await,
        team: rani.make_team("gudang", &[rani.id]).await,
        project,
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_is_not_theirs_looks_as_if_it_were_not_there(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    world.make_guest(budi).await;
    let there = of_rani(&world).await;
    let before = rani.snapshot().await;
    let missing = Things::missing();
    for (person, may_use_teams) in [(dewi, true), (budi, false), (sari, false)] {
        for (known, unknown) in there.commands().into_iter().zip(missing.commands()) {
            let is_team = serde_json::to_string(&known).unwrap().contains("\"team\":");
            if is_team && may_use_teams {
                continue;
            }
            let answer = person.send(&batch(vec![known.clone()])).await;
            assert_eq!(answer.outcome, refused(UNAVAILABLE), "{known:?}");
            assert_eq!(person.try_to(unknown).await, answer.outcome, "{known:?}");
        }
        // What does nothing says nothing either.
        for conversation in [there.conversation, missing.conversation] {
            for command in [
                drafts(in_chat(conversation), "", None),
                Command::DropWords {
                    place: in_chat(conversation),
                    version: before.seq,
                },
                Command::OrderRows {
                    rows: vec![conversation],
                },
                Command::TakeOver(Kept {
                    choices: vec![inupm_protocol::ChatChoice {
                        conversation,
                        is_starred: true,
                        section: Some(there.section),
                        attention: Attention::All,
                        muted_until: None,
                    }],
                    views: vec![new_view(ViewPlace::Channel { id: conversation }, "x")],
                    ..Kept::default()
                }),
            ] {
                let seq = person.snapshot().await.seq;
                let answer = person.send(&batch(vec![command])).await;
                assert_eq!((answer.outcome, answer.seq), (Outcome::Accepted, seq));
            }
        }
    }
    budi.refused(Command::CreateTeam(new_team("lain", &[])), UNAVAILABLE)
        .await;
    // Their own section in a place that they see, and one of someone else.
    let umum = dewi.channel("umum").await;
    for section in [there.section, missing.section] {
        dewi.refused(puts(umum, Some(section)), UNAVAILABLE).await;
    }
    // Every record of Rani is as it was.
    let after = rani.snapshot().await;
    assert_eq!(after.seq, before.seq);
    assert_eq!(after.scopes, before.scopes);
    for person in [dewi, budi, sari] {
        let (_, body) = person
            .get(&inupm_protocol::http::snapshot(person.workspace))
            .await;
        assert!(!body.contains("rahasia") && !body.contains("pribadi-rani"));
    }
}

fn without_numbers(frame: &str) -> String {
    // Whoever comes or goes is told before it.
    let frames = serde_json::Deserializer::from_str(frame);
    let frames = frames.into_iter::<serde_json::Value>();
    let mut frame = frames.last().unwrap().unwrap();
    for name in ["from", "to"] {
        assert!(frame[name].take().is_u64(), "{name}");
    }
    frame.to_string()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn others_hear_the_same_whatever_someone_does_for_themselves(pool: PgPool) {
    logs::listen();
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let root = dewi.say(umum, "Halo").await;
    let task = dewi.plan(gudang, "Rak").await;
    let before = dewi.snapshot().await;
    let mut live = dewi.open(before.epoch, before.seq).await;
    live.hello().await;
    let secret = "zamrudrahasia";
    let word = |nth: usize| format!("{secret} {nth}");
    let section = section_id();
    let view = new_view(ViewPlace::Project { id: gudang }, &word(1));
    let mut waits = NewMessage::text(message_id(), umum, word(2));
    waits.shares = Some(task);
    let message = waits.id;
    let place = DraftPlace::Thread { id: root };
    let at: Timestamp = ahead(DAY);
    let commands = vec![
        // What a mark tells the others is known: that something happened.
        Command::MarkRead {
            conversation: umum,
            seen: inupm_protocol::Position(1),
        },
        creates_section(section, &word(3)),
        stars(umum, true),
        puts(umum, Some(section)),
        Command::SetAttention {
            conversation: umum,
            to: Attention::Nothing,
            muted_until: Some(at),
        },
        Command::OrderRows { rows: vec![umum] },
        Command::SortShelf {
            shelf: Shelf::Section { id: section },
            order: RowOrder::Name,
        },
        Command::RenameSection {
            section,
            name: word(4),
        },
        Command::DeleteSection { section },
        Command::RestoreSection { section },
        Command::SaveView(view.clone()),
        Command::RenameView {
            view: view.id,
            name: word(5),
        },
        Command::ChangeView {
            view: view.id,
            setup: word(6),
        },
        Command::DeleteView { view: view.id },
        Command::RestoreView { view: view.id },
        drafts(place, &word(7), None),
        drafts(place, &word(8), None),
        drafts(DraftPlace::Task { id: task }, &word(9), None),
        schedules(waits, at),
        Command::EditScheduled {
            message,
            body: word(10),
        },
        Command::MoveScheduled {
            message,
            at: ahead(2 * DAY),
        },
        Command::DeleteScheduled { message },
        Command::RestoreScheduled { message },
        Command::TakeOver(Kept {
            sections: vec![KeptSection {
                id: section_id(),
                name: word(11),
            }],
            settings: inupm_protocol::Settings {
                keywords: vec![word(12)],
                ..Default::default()
            },
            ..Kept::default()
        }),
        Command::DeleteScheduled { message },
    ];
    let count = commands.len();
    let mut frames = Vec::new();
    for command in commands {
        let seq = rani.act(command.clone()).await;
        let from = live.heard.len();
        assert_eq!(live.delivery().await.to, seq, "{command:?}");
        frames.push(without_numbers(&live.heard[from..]));
    }
    assert_eq!(frames, vec![frames[0].clone(); count]);
    let after = dewi.snapshot().await;
    let changed = after.scopes.iter().zip(&before.scopes);
    for (after, before) in changed {
        assert_eq!(after, before);
    }
    // Refusals, also those of the database, and what goes wrong.
    rani.refused(creates_section(section_id(), &word(13).repeat(20)), INVALID)
        .await;
    let break_it = "ALTER TABLE sections ADD CONSTRAINT odd CHECK (name NOT LIKE '%14')";
    sqlx::query(break_it).execute(&world.pool).await.unwrap();
    let sent = batch(vec![creates_section(section_id(), &word(14))]);
    let (status, body) = rani.post(&sent).await;
    assert_eq!(status, 503);
    assert!(!body.contains(secret), "{body}");
    let log = logs::all();
    let lines = log.lines().filter(|it| it.contains("inupm_server"));
    let lines: Vec<_> = lines.collect();
    assert_ne!(lines, [""; 0]);
    for line in lines {
        assert!(!line.contains(secret), "{line}");
    }
}

/// The answer to each was lost, so it comes again.
#[sqlx::test(migrator = "MIGRATOR")]
async fn everything_that_comes_twice_happens_once(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let [section, other] = [section_id(), section_id()];
    let team = new_team("tim", &[]);
    let id = team.id;
    let [view, second] = ["a", "b"].map(|it| new_view(ViewPlace::Project { id: gudang }, it));
    let [first, last] = ["a", "b"].map(|it| NewMessage::text(message_id(), umum, it));
    let (message, now) = (first.id, last.id);
    let commands = vec![
        creates_section(section, "Klien"),
        creates_section(other, "Tim"),
        creates_section(section_id(), "klien"),
        stars(umum, true),
        puts(umum, Some(section)),
        Command::SetAttention {
            conversation: umum,
            to: Attention::Mentions,
            muted_until: None,
        },
        Command::PlaceSection {
            section,
            after: Some(other),
        },
        Command::DeleteSection { section },
        Command::RestoreSection { section },
        Command::OrderRows { rows: vec![umum] },
        Command::SaveView(view.clone()),
        Command::SaveView(second),
        Command::RenameView {
            view: view.id,
            name: "b".to_owned(),
        },
        Command::DeleteView { view: view.id },
        Command::RestoreView { view: view.id },
        drafts(in_chat(umum), "satu", None),
        drafts(in_chat(umum), "dua", None),
        Command::CreateTeam(team),
        Command::SetTeamMember {
            team: id,
            member: rani.id,
            is_in: true,
        },
        Command::DeleteTeam { team: id },
        Command::RestoreTeam { team: id },
        schedules(first, ahead(DAY)),
        Command::DeleteScheduled { message },
        Command::RestoreScheduled { message },
        schedules(last, ahead(DAY)),
        sends_now(now),
        Command::TakeOver(Kept {
            sections: vec![KeptSection {
                id: section_id(),
                name: "Tim".to_owned(),
            }],
            settings: inupm_protocol::Settings {
                keywords: vec!["rak".to_owned()],
                ..Default::default()
            },
            ..Kept::default()
        }),
    ];
    for command in commands {
        let sent = batch(vec![command]);
        let answer = rani.send(&sent).await;
        assert_eq!(answer.outcome, Outcome::Accepted, "{sent:?}");
        let before = rani.snapshot().await;
        assert_eq!(rani.send(&sent).await, answer, "{sent:?}");
        let after = rani.snapshot().await;
        assert_eq!((after.seq, &after.scopes), (before.seq, &before.scopes));
    }
}

/// One lock is for the whole company, and this is one command.
#[sqlx::test(migrator = "MIGRATOR")]
async fn taking_over_a_lot_keeps_nobody_waiting(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let settings = |keywords, orders| {
        Command::TakeOver(Kept {
            settings: inupm_protocol::Settings {
                keywords,
                orders,
                ..Default::default()
            },
            ..Default::default()
        })
    };
    let words = (0..100_000).map(|nth| format!("kata{nth}")).collect();
    let same = vec!["kata0".to_owned(); 100_000];
    let order = inupm_protocol::ShelfOrder {
        shelf: Shelf::Section { id: section_id() },
        order: RowOrder::Name,
    };
    for (words, orders) in [
        (words, Vec::new()),
        (same, Vec::new()),
        (Vec::new(), vec![order; 20_000]),
    ] {
        let began = std::time::Instant::now();
        rani.act(settings(words, orders)).await;
        assert!(began.elapsed().as_millis() < 2000, "{began:?}");
    }
    let known = rani.copy().await.settings().keywords;
    assert_eq!(known.len(), inupm_protocol::limits::KEYWORDS);
}

/// Whatever someone puts into a command, the answer is no error of the server.
#[sqlx::test(migrator = "MIGRATOR")]
async fn odd_values_are_refused_and_no_more(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let it = of_rani(&world).await;
    rani.act(Command::RestoreScheduled {
        message: it.planned,
    })
    .await;
    let said = world.dewi.say(umum, "@Rani tolong").await;
    let item = rani.news().await[0].id;
    let highest = InboxItemId::new(InboxItemId::LIMIT - 1).unwrap();
    let (section, view, team, message) = (it.section, it.view, it.team, it.planned);
    let mut commands = Vec::new();
    let odd = [
        "",
        "\0",
        "a\0b",
        "\u{202e}a\u{200b}",
        "\u{feff}",
        "\r\n\t",
        "İ ß ﬀ",
        "%_\\'\"",
        "((((*",
    ];
    for odd in odd {
        let text = || odd.to_owned();
        for place in [
            in_chat(umum),
            DraftPlace::Thread { id: said },
            DraftPlace::Unknown,
        ] {
            commands.push(drafts(place, odd, None));
        }
        commands.extend([
            schedules(NewMessage::text(message_id(), umum, odd), ahead(DAY)),
            Command::EditScheduled {
                message,
                body: text(),
            },
            creates_section(section_id(), odd),
            Command::RenameSection {
                section,
                name: text(),
            },
            Command::SaveView(new_view(ViewPlace::Mine, odd)),
            Command::RenameView { view, name: text() },
            Command::ChangeView {
                view,
                setup: text(),
            },
            Command::CreateTeam(new_team(odd, &[rani.id, rani.id])),
            Command::RenameTeam {
                team,
                name: text(),
                only_if: Some(text()),
            },
            Command::RemoveKeyword { word: text() },
            Command::TakeOver(Kept {
                sections: vec![KeptSection {
                    id: section_id(),
                    name: text(),
                }],
                views: vec![new_view(ViewPlace::Unknown, odd)],
                settings: inupm_protocol::Settings {
                    keywords: vec![text()],
                    ..Default::default()
                },
                ..Kept::default()
            }),
        ]);
        for place in [None, Some(0), Some(u32::MAX)] {
            commands.push(Command::AddKeyword {
                word: text(),
                place,
            });
        }
    }
    // Words that are found with what someone chose.
    commands.push(says(message_id(), umum, "%_\\'\" i̇ ss ff ((((* \u{202e}a"));
    for millis in [i64::MIN, -1, 0, i64::MAX] {
        let at = Timestamp::from_unix_millis(millis);
        let written = Command::SetDraft {
            place: in_chat(umum),
            text: format!("kata {millis}"),
            written_at: at,
            over: None,
        };
        commands.extend([
            written,
            schedules(NewMessage::text(message_id(), umum, "Halo"), at),
            Command::MoveScheduled { message, at },
            Command::SetQuiet {
                until: Some(at),
                skipped_until: Some(at),
            },
            Command::SetAttention {
                conversation: umum,
                to: Attention::Mentions,
                muted_until: Some(at),
            },
        ]);
        for up_to in [Seq(0), Seq(u64::MAX)] {
            commands.push(Command::PutOff {
                items: vec![item, item, highest],
                until: Some(at),
                up_to,
            });
        }
    }
    for seq in [0, u64::MAX / 2, u64::MAX / 2 + 1, u64::MAX].map(Seq) {
        let items = || vec![item, highest];
        let place = in_chat(umum);
        commands.extend([
            drafts(place, "lain", Some(seq)),
            Command::DropWords {
                place,
                version: seq,
            },
            Command::ReadInbox {
                about: InboxSubject::Thread { message: said },
                up_to: seq,
            },
            Command::MarkInbox {
                items: items(),
                is_read: false,
                up_to: seq,
            },
            Command::ClearInbox {
                items: items(),
                is_cleared: true,
                up_to: seq,
            },
        ]);
    }
    for command in commands {
        let (status, body) = rani.post(&batch(vec![command.clone()])).await;
        assert!(matches!(status, 200 | 400), "{status} {body} {command:?}");
    }
    let mut copy = rani.copy().await;
    let mut live = rani.follow(&copy).await;
    for millis in [i64::MIN, i64::MAX] {
        let at = Timestamp::from_unix_millis(millis);
        for filter in common::inbox::LISTS {
            let before = Some(inupm_protocol::InboxPlace { at, item: highest });
            copy.load(&mut live, Load::Inbox { filter, before }).await;
        }
    }
    world.counts_every_byte().await;
}
