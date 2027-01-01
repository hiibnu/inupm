//! Which event makes which item for whom, and what its member does with it.
//! Sections 49 to 52 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use std::collections::BTreeMap;

use common::{inbox::*, own::*, work::*, *};
use inupm_protocol::{
    Attention, Availability, Command, CommentId, InboxFilter, InboxItem, InboxItemId, InboxReason,
    InboxSubject, MemberId, MessageId, MinuteOfDay, NewComment, NewMessage, NewTask, Outcome,
    Position, ProfileField, QuietHours, RecordKey, Seq, TaskField, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// People who never open the application.
const OTHERS: &str = "
    WITH accounts AS (
        INSERT INTO accounts (email, name)
        SELECT lower(name) || '@orang.test', name
        FROM unnest(ARRAY['Eka', 'Fajar', 'Hadi', 'Indah', 'Joko']) AS name RETURNING id, name
    ), members AS (
        INSERT INTO members (workspace_id, account_id, name, access, is_active, availability)
        SELECT m.workspace_id, a.id, a.name, 'member', a.name <> 'Indah',
            CASE a.name WHEN 'Joko' THEN 'away' ELSE 'open' END
        FROM accounts a, members m WHERE m.name = 'Rani' RETURNING workspace_id, id, name
    )
    INSERT INTO conversation_members (workspace_id, conversation_id, member_id, place)
    SELECT c.workspace_id, c.id, m.id, 100 + row_number() OVER () FROM members m
        JOIN conversations c ON c.workspace_id = m.workspace_id
    WHERE c.name = 'umum' AND m.name <> 'Hadi'
";

/// Who has a living item about this, and why.
async fn told(world: &World, about: RecordKey) -> BTreeMap<String, String> {
    let (column, id) = match about {
        RecordKey::Message { id } => ("message_id", i64::from(id)),
        RecordKey::Comment { id } => ("comment_id", id.into()),
        RecordKey::Task { id } => ("comment_id IS NULL AND task_id", id.into()),
        _ => unreachable!("no item is about it"),
    };
    let find = format!(
        "SELECT m.name, k.reason FROM known_items k
            JOIN members m ON m.workspace_id = k.workspace_id AND m.id = k.member_id
        WHERE k.is_living AND {column} = $1 ORDER BY m.name"
    );
    let query = sqlx::query_as::<_, (String, String)>(sqlx::AssertSqlSafe(find));
    let rows = query.bind(id).fetch_all(&world.pool).await.unwrap();
    let count = rows.len();
    let told: BTreeMap<_, _> = rows.into_iter().collect();
    assert_eq!(told.len(), count, "one item for one thing");
    told
}

async fn id_of(world: &World, name: &str) -> MemberId {
    let find = "SELECT id FROM members WHERE name = $1";
    let query = sqlx::query_scalar::<_, i64>(find).bind(name);
    let id = query.fetch_one(&world.pool).await.unwrap();
    id.try_into().unwrap()
}

/// `who`, all for the same reason.
fn all(reason: &str, who: &[&str]) -> BTreeMap<String, String> {
    let who = who.iter().map(|it| ((*it).to_owned(), reason.to_owned()));
    who.collect()
}

fn both(
    mut one: BTreeMap<String, String>,
    other: BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    one.extend(other);
    one
}

fn message(id: MessageId) -> RecordKey {
    RecordKey::Message { id }
}

fn with_word(word: &str, place: Option<u32>) -> Command {
    Command::AddKeyword {
        word: word.to_owned(),
        place,
    }
}

fn changes_words(message: MessageId, body: &str) -> Command {
    Command::EditMessage {
        message,
        body: body.to_owned(),
    }
}

fn now_away(is_away: bool) -> Command {
    Command::ChangeProfile {
        to: ProfileField::Availability {
            value: if is_away {
                Availability::Away
            } else {
                Availability::Open
            },
        },
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn words_reach_whoever_they_call(pool: PgPool) {
    let world = World::new(pool).await;
    world.run(OTHERS).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let (eka, hadi) = (id_of(&world, "Eka").await, id_of(&world, "Hadi").await);
    rani.make_team("gudang", &[rani.id, dewi.id, eka, hadi])
        .await;
    budi.act(with_word("Invoice", None)).await;
    // None of this has a say.
    dewi.act(Command::SetAttention {
        conversation: umum,
        to: Attention::Nothing,
        muted_until: Some(ahead(DAY)),
    })
    .await;
    dewi.act(Command::SetQuiet {
        until: Some(ahead(DAY)),
        skipped_until: None,
    })
    .await;
    let everyone = ["Budi", "Dewi", "Eka", "Fajar", "Joko"];
    let present = ["Budi", "Dewi", "Eka", "Fajar"];
    let table: [(&str, &[&str]); 14] = [
        ("Halo Dewi dan semuanya", &[]),
        ("Halo @dewi, tolong", &["Dewi"]),
        ("@kanal rapat", &everyone),
        ("@channel rapat", &everyone),
        ("@sini rapat", &present),
        ("@here rapat", &present),
        ("Untuk @gudang", &["Dewi", "Eka"]),
        ("Cek INVOICE.", &["Budi"]),
        ("Cek invoices", &[]),
        // Not here, not at work any more, and who writes it.
        ("@Hadi @Indah @Rani", &[]),
        ("@Dewi @gudang @kanal @sini invoice", &everyone),
        ("@siapa @", &[]),
        ("surat@dewi.example", &[]),
        ("@Budi @Dewi", &["Budi", "Dewi"]),
    ];
    for (body, who) in table {
        let id = rani.say(umum, body).await;
        assert_eq!(
            told(&world, message(id)).await,
            all("mention", who),
            "{body}"
        );
    }
    assert_eq!(told(&world, message(message_id())).await, BTreeMap::new());

    // A thread: who follows it, and who is called.
    let root = dewi.say(umum, "Tanya").await;
    budi.reply(umum, root).await;
    let new = |body: &str| NewMessage {
        thread: Some(root),
        ..NewMessage::text(message_id(), umum, body)
    };
    let replies = |new: NewMessage| async {
        let id = new.id;
        rani.act(Command::SendMessage(new)).await;
        told(&world, message(id)).await
    };
    assert_eq!(replies(new("ya")).await, all("reply", &["Budi", "Dewi"]));
    let echoed = NewMessage {
        echo: Some(message_id()),
        ..new("ya, @Budi")
    };
    let expected = both(all("reply", &["Dewi"]), all("mention", &["Budi"]));
    assert_eq!(replies(echoed.clone()).await, expected);
    let echo = echoed.echo.unwrap();
    assert_eq!(told(&world, message(echo)).await, BTreeMap::new());
    budi.act(Command::FollowThread {
        thread: root,
        is_followed: false,
    })
    .await;
    assert_eq!(replies(new("ya")).await, all("reply", &["Dewi"]));
    // A name makes someone follow, a keyword and `@sini` do not.
    assert_eq!(
        replies(new("@Eka dan invoice")).await,
        both(all("reply", &["Dewi"]), all("mention", &["Budi", "Eka"]))
    );
    let expected = both(all("reply", &["Eka"]), all("mention", &["Dewi"]));
    assert_eq!(replies(new("@Dewi")).await, expected);
    replies(new("@sini")).await;
    let expected = all("reply", &["Dewi", "Eka"]);
    assert_eq!(replies(new("ya")).await, expected);

    // Lines, quotes, and cards call nobody.
    let before = world.number("SELECT count(*) FROM inbox_items").await;
    let quoted = budi.say(umum, "tanpa siapa pun").await;
    rani.act(Command::SendMessage(passes_on(umum, quoted)))
        .await;
    rani.act(sets_channel(
        umum,
        inupm_protocol::ChannelField::Description {
            value: "@kanal invoice @Dewi".to_owned(),
        },
    ))
    .await;
    let gudang = rani.project("Gudang").await;
    let card = rani.plan(gudang, "@kanal invoice @Dewi").await;
    rani.act(Command::SendMessage(shares(umum, card))).await;
    let after = world.number("SELECT count(*) FROM inbox_items").await;
    assert_eq!(after, before);

    // Budi is away now, as they said themselves.
    budi.act(now_away(true)).await;
    let id = rani.say(umum, "@sini").await;
    let expected = all("mention", &["Dewi", "Eka", "Fajar"]);
    assert_eq!(told(&world, message(id)).await, expected);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn comments_reactions_and_tasks_reach_whoever_has_to_do_with_them(pool: PgPool) {
    let world = World::new(pool).await;
    world.run(OTHERS).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let umum = rani.channel("umum").await;
    let (eka, fajar) = (id_of(&world, "Eka").await, id_of(&world, "Fajar").await);
    let new = new_task(gudang, "Rak", dewi.id);
    let task = new.id;
    rani.act(Command::CreateTask(new)).await;
    let of_task = RecordKey::Task { id: task };
    assert_eq!(told(&world, of_task).await, all("assigned", &["Dewi"]));
    rani.act(helps(task, eka, true)).await;
    let first = budi.comment(task, "Sudah?").await;
    let key = |id: CommentId| RecordKey::Comment { id };
    assert_eq!(
        told(&world, key(first)).await,
        all("comment", &["Dewi", "Eka", "Rani"])
    );
    let writes = |body: &str, answers| NewComment {
        answers,
        ..new_comment(task, body, &[])
    };
    let answer = |new: NewComment| async {
        let id = new.id;
        rani.act(Command::AddComment(new)).await;
        told(&world, key(id)).await
    };
    let expected = both(all("reply", &["Budi"]), all("comment", &["Dewi", "Eka"]));
    assert_eq!(answer(writes("Belum", Some(first))).await, expected);
    // Hadi is in no conversation, and sees the project all the same.
    let expected = both(
        all("mention", &["Budi", "Hadi"]),
        all("comment", &["Dewi", "Eka"]),
    );
    assert_eq!(answer(writes("@Budi @Hadi", Some(first))).await, expected);
    // A guest who does not see the project hears nothing.
    world
        .sql(
            "UPDATE members SET access = 'guest' WHERE workspace_id = $1 AND id = $2",
            eka,
        )
        .await;
    let expected = both(
        all("mention", &["Budi", "Dewi", "Fajar", "Hadi", "Joko"]),
        all("", &[]),
    );
    assert_eq!(answer(writes("@kanal", None)).await, expected);
    let expected = all("mention", &["Budi", "Dewi", "Fajar", "Hadi"]);
    assert_eq!(answer(writes("@sini", None)).await, expected);

    // Reactions go to the author alone, and not from themselves.
    let halo = dewi.say(umum, "Halo").await;
    dewi.act(reacts(halo, "👍", true)).await;
    assert_eq!(told(&world, message(halo)).await, all("", &[]));
    rani.act(reacts(halo, "👍", true)).await;
    assert_eq!(
        told(&world, message(halo)).await,
        all("reaction", &["Dewi"])
    );
    rani.act(likes(first, true)).await;
    let expected = both(
        all("comment", &["Dewi", "Eka", "Rani"]),
        all("reaction", &["Budi"]),
    );
    assert_eq!(told(&world, key(first)).await, expected);
    let dalam = rani.make_channel("dalam", true, &[dewi.id]).await;
    let hers = dewi.say(dalam, "Halo").await;
    rani.act(removes(dalam, dewi.id)).await;
    rani.act(reacts(hers, "👍", true)).await;
    assert_eq!(told(&world, message(hers)).await, all("", &[]));

    // Another owner, in each way there is.
    let owns = |value| sets(task, TaskField::Owner { value });
    rani.act(owns(budi.id)).await;
    assert_eq!(
        told(&world, of_task).await,
        all("assigned", &["Budi", "Dewi"])
    );
    rani.act(Command::ChangeTask {
        task,
        to: TaskField::Owner { value: fajar },
        only_if: Some(TaskField::Owner { value: budi.id }),
    })
    .await;
    rani.act(owns(rani.id)).await;
    dewi.act(owns(dewi.id)).await;
    let expected = all("assigned", &["Budi", "Dewi"]);
    assert_eq!(told(&world, of_task).await, expected);
    let many: Vec<_> = [dewi.id, rani.id, budi.id]
        .map(|it| new_task(gudang, "Banyak", it))
        .into();
    let ids: Vec<_> = many.iter().map(|it: &NewTask| it.id).collect();
    rani.act(Command::CreateTasks { tasks: many }).await;
    for (id, who) in ids.into_iter().zip([&["Dewi"][..], &[], &["Budi"]]) {
        let about = RecordKey::Task { id };
        assert_eq!(told(&world, about).await, all("assigned", who));
    }
    // Neither a helper nor the owner of a step.
    let other = rani.plan(gudang, "Lain").await;
    rani.act(helps(other, dewi.id, true)).await;
    let mut step = new_step("Satu");
    step.owner = Some(dewi.id);
    rani.act(adds_step(other, step, None)).await;
    let about = RecordKey::Task { id: other };
    assert_eq!(told(&world, about).await, all("", &[]));
}

/// The item of this reason in an inbox.
fn of(copy: &Copy, reason: InboxReason) -> Option<InboxItem> {
    copy.items().find(|it| it.reason == reason).cloned()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn later_changes_reach_the_item(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let (mut copy, mut live) = dewi.inbox().await;

    // An edit calls someone new, and a second time nobody.
    let said = rani.say(umum, "Halo").await;
    let seq = rani.act(changes_words(said, "Halo @Dewi")).await;
    copy.follow_to(&mut live, seq).await;
    let item = of(&copy, InboxReason::Mention).unwrap();
    assert_eq!(item.raised, seq);
    assert!(!item.is_read);
    let seq = dewi.act(reads(about_thread(said), copy.cursor)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.item(item.id).unwrap().is_read);
    for body in ["Halo", "Halo lagi @Dewi"] {
        let seq = rani.act(changes_words(said, body)).await;
        copy.follow_to(&mut live, seq).await;
        assert_eq!(copy.item(item.id).unwrap().raised, item.raised);
        assert!(copy.item(item.id).unwrap().is_read);
    }
    // Gone with its message, and back as it was.
    let was = copy.item(item.id).unwrap().clone();
    let seq = rani.act(Command::DeleteMessage { message: said }).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.item(item.id), None);
    copy.must_match(dewi).await;
    let seq = rani.act(Command::RestoreMessage { message: said }).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.item(item.id), Some(&was));
    copy.must_match(dewi).await;

    // A reply that calls someone later becomes the mention.
    let root = dewi.say(umum, "Tanya").await;
    let reply = rani.reply(umum, root).await;
    copy.follow_to(&mut live, rani.snapshot().await.seq).await;
    let first = of(&copy, InboxReason::Reply).unwrap();
    let up_to = copy.cursor;
    dewi.act(clears(&[first.id], true, up_to)).await;
    let seq = rani.act(changes_words(reply, "@Dewi")).await;
    copy.follow_to(&mut live, seq).await;
    let now = copy.item(first.id).unwrap().clone();
    assert_eq!((now.reason, now.raised), (InboxReason::Mention, seq));
    assert!(!now.is_cleared && !now.is_read);

    // Reactions: the last one is named, and a further one brings it up again.
    let halo = dewi.say(umum, "Bagus").await;
    let feels = |emoji: &str, is_on| reacts(halo, emoji, is_on);
    rani.act(feels("👍", true)).await;
    let seq = budi.act(feels("🎉", true)).await;
    copy.follow_to(&mut live, seq).await;
    let item = of(&copy, InboxReason::Reaction).unwrap();
    assert_eq!((item.from, item.raised), (budi.id, seq));
    let up_to = copy.cursor;
    dewi.act(reads(about_thread(halo), up_to)).await;
    let seq = dewi.act(clears(&[item.id], true, up_to)).await;
    copy.follow_to(&mut live, seq).await;
    let seq = budi.act(feels("🎉", false)).await;
    copy.follow_to(&mut live, seq).await;
    let now = copy.item(item.id).unwrap();
    assert_eq!((now.from, now.raised), (rani.id, item.raised));
    assert!(now.is_cleared && now.is_read);
    let seq = rani.act(feels("👍", false)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.item(item.id), None);
    let seq = budi.act(feels("👍", true)).await;
    copy.follow_to(&mut live, seq).await;
    let now = copy.item(item.id).unwrap();
    assert_eq!((now.from, now.raised), (budi.id, seq));
    assert!(!now.is_cleared && !now.is_read);
    copy.must_match(dewi).await;

    // A task that moves takes its items along, or out of sight.
    let new = new_task(gudang, "Rak", dewi.id);
    let task = new.id;
    rani.act(Command::CreateTask(new)).await;
    rani.comment(task, "Sudah?").await;
    let other = rani.make_project("Lain", "LA").await;
    let seq = rani.act(moves(task, gudang, other)).await;
    copy.follow_to(&mut live, seq).await;
    let of_task = |copy: &Copy| {
        let items = copy
            .items()
            .filter(|it| subject(it.source) == about_task(task));
        items.map(|it| it.source.scope()).collect::<Vec<_>>()
    };
    let there = inupm_protocol::Scope::Project { id: other };
    assert_eq!(of_task(&copy), [there; 2]);
    copy.must_match(dewi).await;
    let seq = rani.act(Command::DeleteTask { task }).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(of_task(&copy), []);
    let seq = rani.act(Command::RestoreTask { task }).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(of_task(&copy), [there; 2]);
    copy.must_match(dewi).await;

    // Rights go and come back, and the items with them.
    let dalam = rani.make_channel("dalam", true, &[dewi.id]).await;
    rani.say(dalam, "@Dewi rahasia").await;
    copy.follow_to(&mut live, rani.snapshot().await.seq).await;
    let hidden = copy
        .items()
        .find(|it| it.source.scope() == inupm_protocol::Scope::Conversation { id: dalam });
    let hidden = hidden.unwrap().clone();
    let rows = copy.counts().all.rows;
    let seq = rani.act(removes(dalam, dewi.id)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.item(hidden.id), None);
    assert_eq!(copy.counts().all.rows, rows - 1);
    copy.must_match(dewi).await;
    let seq = rani.act(adds(dalam, dewi.id)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.counts().all.rows, rows);
    copy.load_list(&mut live, InboxFilter::All).await;
    assert_eq!(copy.item(hidden.id), Some(&hidden));
    copy.must_match(dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_member_reads_clears_and_puts_off(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let said = rani.say(umum, "@Dewi satu").await;
    let other = rani.say(umum, "@Dewi dua").await;
    let (mut copy, mut live) = dewi.inbox().await;
    let find = |copy: &Copy, id: MessageId| {
        let item = copy
            .items()
            .find(|it| subject(it.source) == about_thread(id));
        item.unwrap().clone()
    };
    let first = find(&copy, said);
    let id = first.id;
    let up_to = copy.cursor;
    macro_rules! does {
        ($command:expr) => {{
            let seq = dewi.act($command).await;
            copy.follow_to(&mut live, seq).await;
            copy.must_match(dewi).await;
            copy.item(id).cloned().unwrap()
        }};
    }
    // Every command sets a value. Twice is once, and is no batch.
    let until = ahead(DAY);
    for command in [
        marks(&[id], true, up_to),
        marks(&[id], false, up_to),
        reads(about_thread(said), up_to),
        clears(&[id], true, up_to),
        clears(&[id], false, up_to),
        puts_off(&[id], Some(until), up_to),
        puts_off(&[id], None, up_to),
        puts_off(&[id], Some(ahead(-DAY)), up_to),
    ] {
        does!(command.clone());
        let seq = copy.cursor;
        assert_eq!(dewi.act(command).await, seq);
        assert_eq!(dewi.snapshot().await.seq, seq);
    }

    // Undo brings back exactly what was there.
    does!(puts_off(&[id], None, up_to));
    let was = does!(marks(&[id], true, up_to));
    assert!(was.is_read && was.shown_at == was.at);
    assert!(does!(clears(&[id], true, up_to)).is_cleared);
    assert_eq!(does!(clears(&[id], false, up_to)), was);
    let away = does!(puts_off(&[id], Some(until), up_to));
    assert_eq!((away.later, away.is_read), (Some(until), false));
    let counts = copy.counts();
    assert_eq!((counts.all.rows, counts.later.rows), (1, 1));
    does!(puts_off(&[id], None, up_to));
    assert_eq!(does!(marks(&[id], true, up_to)), was);
    // Something that had come back keeps its place.
    let back = ahead(-2 * DAY);
    let came = does!(puts_off(&[id], Some(back), up_to));
    assert_eq!((came.shown_at, came.later, came.at), (back, None, was.at));
    does!(puts_off(&[id], Some(until), up_to));
    assert_eq!(does!(puts_off(&[id], Some(back), up_to)), came);

    // What was raised since stays untouched.
    let old = Seq(first.raised.0 - 1);
    for command in [
        marks(&[id], true, old),
        reads(about_thread(said), old),
        clears(&[id], true, old),
        puts_off(&[id], Some(until), old),
    ] {
        assert_eq!(does!(command), came);
    }

    // Reading in the conversation, by an edit also behind the mark.
    let place = copy.message(other).unwrap().position;
    does!(Command::MarkRead {
        conversation: umum,
        seen: place,
    });
    assert!(copy.items().all(|it| it.is_read));
    assert_eq!(copy.counts().all.unread, 0);
    let plain = rani.say(umum, "Halo").await;
    copy.follow_to(&mut live, rani.snapshot().await.seq).await;
    let seen = copy.message(plain).unwrap().position;
    let read = Command::MarkRead {
        conversation: umum,
        seen,
    };
    does!(read.clone());
    let seq = rani.act(changes_words(plain, "Halo @Dewi")).await;
    copy.follow_to(&mut live, seq).await;
    assert!(!find(&copy, plain).is_read);
    does!(read);
    assert!(find(&copy, plain).is_read);

    // Replies are read in their thread, and only as far as someone read.
    let root = dewi.say(umum, "Tanya").await;
    let mut positions = Vec::new();
    for body in ["ya", "@Dewi ya"] {
        let new = NewMessage {
            thread: Some(root),
            echo: Some(message_id()),
            ..NewMessage::text(message_id(), umum, body)
        };
        let id = new.id;
        rani.act(Command::SendMessage(new)).await;
        copy.follow_to(&mut live, rani.snapshot().await.seq).await;
        let find = "SELECT position FROM messages WHERE id = $1";
        let query = sqlx::query_scalar::<_, i64>(find).bind(i64::from(id));
        let place = query.fetch_one(&world.pool).await.unwrap();
        positions.push(Position(place.try_into().unwrap()));
    }
    let unread = |copy: &Copy| copy.items().filter(|it| !it.is_read).count();
    does!(Command::MarkRead {
        conversation: umum,
        seen: Position(positions[1].0 + 5),
    });
    assert_eq!(unread(&copy), 2);
    does!(Command::MarkThreadRead {
        thread: root,
        seen: positions[0],
    });
    assert_eq!(unread(&copy), 1);
    does!(Command::MarkThreadRead {
        thread: root,
        seen: positions[1],
    });
    assert_eq!(unread(&copy), 0);
    does!(Command::MarkUnread {
        conversation: umum,
        from: Position(1),
    });
    assert_eq!(unread(&copy), 0);
}

/// All four, about these.
fn four(items: &[InboxItemId], about: InboxSubject) -> Vec<Command> {
    let up_to = Seq(1 << 40);
    vec![
        reads(about, up_to),
        marks(items, true, up_to),
        clears(items, true, up_to),
        puts_off(items, Some(ahead(DAY)), up_to),
        puts_off(items, None, up_to),
    ]
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn items_of_someone_else_are_as_good_as_none(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let umum = rani.channel("umum").await;
    let dalam = rani.make_channel("dalam", true, &[dewi.id]).await;
    rani.say(umum, "@Dewi satu").await;
    let said = rani.say(dalam, "@Dewi dua").await;
    world.make_guest(budi).await;
    let hers: Vec<_> = dewi.news().await.iter().map(|it| it.id).collect();
    assert_eq!(hers.len(), 2);
    let dump = world.dump(&["inbox_items"]).await;
    let missing = [InboxItemId::new(999_999).unwrap()];
    for person in [rani, budi, sari] {
        let there = four(&hers, about_thread(said));
        let nowhere = four(&missing, about_thread(message_id()));
        for command in there.into_iter().chain(nowhere) {
            let seq = person.snapshot().await.seq;
            let answer = person.send(&batch(vec![command.clone()])).await;
            assert_eq!(
                (answer.outcome, answer.seq),
                (Outcome::Accepted, seq),
                "{command:?}"
            );
        }
        // Pages show nothing of it either.
        assert_eq!(person.news().await, []);
    }
    assert_eq!(world.dump(&["inbox_items"]).await, dump);
    // What is out of sight cannot be changed, and says nothing.
    rani.act(removes(dalam, dewi.id)).await;
    let dump = world.dump(&["inbox_items"]).await;
    let hidden = hers.iter().max().unwrap();
    for command in four(&[*hidden], about_thread(said)) {
        let seq = dewi.snapshot().await.seq;
        assert_eq!(dewi.act(command).await, seq);
    }
    assert_eq!(world.dump(&["inbox_items"]).await, dump);
    // Nor is anyone else asked how many.
    let up_to = Seq(1);
    let many: Vec<_> = (1..=limits::INBOX_ITEMS as u64 + 1)
        .map(|it| InboxItemId::new(it).unwrap())
        .collect();
    for items in [&[][..], &many] {
        for command in [
            marks(items, true, up_to),
            clears(items, true, up_to),
            puts_off(items, None, up_to),
        ] {
            dewi.refused(command.clone(), INVALID).await;
            sari.refused(command, INVALID).await;
        }
    }
    let far = ahead((limits::LATER_DAYS + 1) * DAY);
    for items in [hers, missing.to_vec()] {
        dewi.refused(puts_off(&items, Some(far), up_to), INVALID)
            .await;
    }
}

fn plain(frame: &str) -> String {
    let frames = serde_json::Deserializer::from_str(frame);
    let frames = frames.into_iter::<serde_json::Value>();
    let mut frame = frames.last().unwrap().unwrap();
    for name in ["from", "to"] {
        assert!(frame[name].take().is_u64(), "{name}");
    }
    frame.to_string()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn others_hear_nothing_of_an_inbox(pool: PgPool) {
    logs::listen();
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let secret = "safirrahasia";
    let said = budi.say(umum, "@Rani tolong").await;
    let up_to = budi.snapshot().await.seq;
    let id = rani.news().await[0].id;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let hours = QuietHours {
        days: 31,
        from: MinuteOfDay::new(22 * 60).unwrap(),
        to: MinuteOfDay::new(6 * 60).unwrap(),
    };
    let word = |word: &str| Command::RemoveKeyword {
        word: word.to_owned(),
    };
    let commands = vec![
        with_word(secret, None),
        with_word("lain", Some(0)),
        word("lain"),
        Command::SetQuietHours { hours: Some(hours) },
        Command::SetQuiet {
            until: None,
            skipped_until: Some(ahead(DAY)),
        },
        Command::SetQuietHours { hours: None },
        marks(&[id], true, up_to),
        marks(&[id], false, up_to),
        reads(about_thread(said), up_to),
        clears(&[id], true, up_to),
        clears(&[id], false, up_to),
        puts_off(&[id], Some(ahead(DAY)), up_to),
        puts_off(&[id], None, up_to),
        stars(umum, true),
    ];
    let mut frames = Vec::new();
    for command in &commands {
        let seq = rani.act(command.clone()).await;
        let from = live.heard.len();
        assert_eq!(live.delivery().await.to, seq, "{command:?}");
        frames.push(plain(&live.heard[from..]));
    }
    assert_eq!(frames, vec![frames[0].clone(); commands.len()]);
    copy.cursor = rani.snapshot().await.seq;
    assert_eq!(copy.records, dewi.copy().await.records);

    // Someone else is called: whoever is not only gets the message, whether a
    // keyword, a name, or nothing brought it to Rani.
    let mut frames = Vec::new();
    for body in [format!("cek {secret}"), format!("cek {}", "x".repeat(12))] {
        let id = message_id();
        let seq = budi.act(says(id, umum, &body)).await;
        let from = live.heard.len();
        assert_eq!(live.delivery().await.to, seq);
        let frame = plain(&live.heard[from..]);
        assert!(!frame.contains("inbox"), "{frame}");
        let mut frame: serde_json::Value = serde_json::from_str(&frame).unwrap();
        for record in frame["records"].as_array_mut().unwrap() {
            for name in ["id", "at", "position", "last"] {
                record.as_object_mut().unwrap().remove(name);
            }
            for hidden in ["/unread", "/content/body"] {
                if let Some(value) = record.pointer_mut(hidden) {
                    value.take();
                }
            }
        }
        frames.push(frame.to_string());
    }
    assert_eq!(frames[0], frames[1]);
    assert_eq!(rani.news().await.len(), 2);

    // Others hear that a pause began and ended, and not until when.
    for until in [Some(ahead(DAY)), Some(ahead(2 * DAY)), None] {
        let seq = rani
            .act(Command::SetQuiet {
                until,
                skipped_until: None,
            })
            .await;
        let from = live.heard.len();
        assert_eq!(live.delivery().await.to, seq);
        let heard = &live.heard[from..];
        if let Some(until) = until {
            assert!(!heard.contains(&until.unix_millis().to_string()));
        }
        assert!(!heard.contains("quiet_until") && !heard.contains("settings"));
    }
    let log = logs::all();
    for line in log.lines().filter(|it| it.contains("inupm_server")) {
        assert!(!line.contains(secret), "{line}");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn keywords_have_an_order_and_an_end(pool: PgPool) {
    let world = World::new(pool).await;
    let dewi = &world.dewi;
    let removes = |word: &str| Command::RemoveKeyword {
        word: word.to_owned(),
    };
    dewi.do_all(vec![
        with_word("stok", None),
        with_word("Faktur", None),
        with_word("  gudang utama ", Some(1)),
        with_word("awal", Some(0)),
        with_word("akhir", Some(99)),
    ])
    .await;
    let words = async || dewi.copy().await.settings().keywords;
    let expected = ["awal", "stok", "gudang utama", "Faktur", "akhir"];
    assert_eq!(words().await, expected);
    // There already, and not there.
    let seq = dewi.snapshot().await.seq;
    assert_eq!(dewi.act(with_word("FAKTUR", Some(0))).await, seq);
    assert_eq!(dewi.act(removes("lain")).await, seq);
    dewi.act(removes("STOK")).await;
    assert_eq!(words().await, ["awal", "gudang utama", "Faktur", "akhir"]);
    for word in ["", "  ", "!?", &"a".repeat(limits::KEYWORD + 1)] {
        dewi.refused(with_word(word, None), INVALID).await;
    }
    for nth in 4..limits::KEYWORDS {
        dewi.act(with_word(&format!("kata {nth}"), None)).await;
    }
    dewi.refused(with_word("satu lagi", None), FULL).await;
    dewi.act(with_word("faktur", None)).await;
    // Of someone else they say nothing.
    world.rani.act(with_word("faktur", None)).await;
}
