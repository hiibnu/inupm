//! Requests for approval: who may ask whom, where a card stands, and that nobody
//! else ever hears of one. Sections 85 and 86 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{approvals::*, inbox::*, work::*, *};
use inupm_protocol::{
    Access, ApprovalCard, ApprovalId, ApprovalKind, ChannelField, Command, CommentSearch,
    ConversationId, Day, FileId, FileSearch, InboxReason, Load, MemberId, Message, MessageContent,
    MessageSearch, NewApproval, Outcome, Posting, Record, ReplyPlace, limits, search,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

type Spoil = fn(&mut NewApproval);

/// Everything that three searches say to someone, as it is written.
async fn found_by(person: &Person, place: ConversationId, author: MemberId) -> Vec<String> {
    let mut texts = Vec::new();
    for words in [TITLE, NOTE, REASON, "987654321", "document", ""] {
        let (words, place) = (words.to_owned(), Some(place));
        let messages = MessageSearch {
            words: words.clone(),
            place,
            ..MessageSearch::default()
        };
        let files = FileSearch {
            words: words.clone(),
            place,
            ..FileSearch::default()
        };
        let comments = CommentSearch {
            words,
            author: Some(author),
            ..CommentSearch::default()
        };
        for (path, body) in [
            (
                search::search_messages(person.workspace),
                serde_json::to_string(&messages).unwrap(),
            ),
            (
                search::search_files(person.workspace),
                serde_json::to_string(&files).unwrap(),
            ),
            (
                search::search_comments(person.workspace),
                serde_json::to_string(&comments).unwrap(),
            ),
        ] {
            let request = person.request(reqwest::Method::POST, &path);
            let answer = request.body(body).send().await.unwrap();
            assert_eq!(answer.status(), 200, "{path}");
            texts.push(answer.text().await.unwrap());
        }
    }
    texts
}

fn tells_nothing(texts: &[String], ids: &[String]) {
    for text in texts {
        // The three names that everyone may know.
        let text = text.replace("asks_approval", "");
        let text = text.replace("\"approval_files\"", "");
        let text = text.replace("approval_requests", "").to_lowercase();
        for secret in ["rahasia", "987654321", "approv", "answered"]
            .into_iter()
            .chain(ids.iter().map(String::as_str))
        {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }
}

fn says_nothing_else(card: &Message, place: ConversationId, author: MemberId) {
    let content = MessageContent::Text {
        body: String::new(),
        is_edited: false,
    };
    let mut expected = Message::new(card.id, place, card.position, author, card.at, content);
    expected.asks_approval = true;
    assert_eq!(*card, expected);
}

/// The same answer to everything, as if it was not there.
async fn can_do_nothing(person: &Person, id: ApprovalId) {
    for command in [
        yes(id),
        no(id, REASON),
        takes_back(id),
        withdraws(id, true),
        withdraws(id, false),
        deletes(id),
    ] {
        person.cannot(command).await;
    }
    // An inbox has nothing about it either, and says so of everything.
    let up_to = person.snapshot().await.seq;
    person.act(reads(about(id), up_to)).await;
}

/// `outsider` is in the same channel, sees the task, and must learn nothing.
async fn nothing_leaks(world: &World, asker: &Person, approver: &Person, outsider: &Person) {
    let sari = &world.sari;
    let umum = asker.channel("umum").await;
    let gudang = asker.project("Gudang").await;
    let task = asker.plan(gudang, "Rak").await;
    let (mut copy, mut live) = outsider.inbox().await;
    let (mut other, mut elsewhere) = sari.inbox().await;
    let (mut known, mut watching) = approver.inbox().await;
    let (before, was) = (copy.clone(), copy.counts());

    let (card, mut new) = with_card(&[approver.id], umum);
    new.task = Some(task);
    new.note = NOTE.to_owned();
    new.what = ApprovalKind::Purchase {
        amount: 987_654_321,
    };
    let id = asker.asks(new).await;
    let bare = new_approval(&[approver.id]);
    let without = asker.asks(bare).await;
    // A delivery tells what is there when it leaves, so the answer stays until
    // everyone heard what they may.
    let seq = approver.act(no(id, REASON)).await;
    copy.follow_to(&mut live, seq).await;
    known.follow_to(&mut watching, seq).await;
    for command in [takes_back(id), yes(id), yes(without), takes_back(without)] {
        approver.act(command).await;
    }
    asker.act(withdraws(without, true)).await;
    asker.act(withdraws(without, false)).await;
    asker.act(deletes(without)).await;
    // The last one is loaded together with those before it.
    let kept = asker.asks(new_approval(&[approver.id])).await;
    let seq = asker.say_seq(umum).await;
    copy.follow_to(&mut live, seq).await;
    known.follow_to(&mut watching, seq).await;
    let seq = sari.say_seq(sari.channel("umum").await).await;
    other.follow_to(&mut elsewhere, seq).await;

    // Those who may read it do.
    known.must_match(approver).await;
    assert!(known.approval(id).is_some() && known.approval(kept).is_some());
    assert!(asker.has(id).await);
    let found = known.approval(id).unwrap();
    assert_eq!((found.task, found.card), (Some(task), Some(card)));
    assert!(watching.heard.contains(REASON));
    assert_eq!(known.message(card), copy.message(card));

    // The outsider, live, after an absence, and anew.
    copy.must_match(outsider).await;
    let mut late = before.clone();
    let mut again = outsider.follow(&before).await;
    late.follow_to(&mut again, copy.cursor).await;
    assert_eq!(late.records, copy.records);
    let (status, snapshot) = outsider
        .get(&inupm_protocol::http::snapshot(outsider.workspace))
        .await;
    assert_eq!(status, 200);
    let mut anew = outsider.copy().await;
    let mut loading = outsider.follow(&anew).await;
    for filter in LISTS {
        assert_eq!(whole(&mut anew, &mut loading, filter).await, []);
    }
    let messages = vec![card];
    anew.load(&mut loading, Load::Messages { messages }).await;
    let mut texts = vec![
        live.heard.clone(),
        again.heard.clone(),
        loading.heard.clone(),
        elsewhere.heard.clone(),
        snapshot,
    ];
    texts.extend(found_by(outsider, umum, asker.id).await);
    let ids = [id, without, kept].map(|it| it.get().to_string());
    tells_nothing(&texts, &ids);
    says_nothing_else(copy.message(card).unwrap(), umum, asker.id);
    assert_eq!(copy.counts(), was);
    assert_eq!(copy.items().count(), 0);
    let told = "SELECT count(DISTINCT member_id) FROM events WHERE kind = 'approval'";
    assert_eq!(world.number(told).await, 2);
    let told = "SELECT count(*) FROM events WHERE kind = 'approval' AND workspace_id = $1
        AND member_id = $2";
    let query = sqlx::query_scalar::<_, i64>(told).bind(i64::from(outsider.workspace));
    let told = query.bind(i64::from(outsider.id)).fetch_one(&world.pool);
    assert_eq!(told.await.unwrap(), 0);

    // Nor by asking for it. Nothing tells one that is there from one that is not.
    for person in [outsider, sari] {
        for one in [id, kept, without, approval_id()] {
            can_do_nothing(person, one).await;
        }
    }
    // Each may do only their own part of it.
    for command in [withdraws(id, true), withdraws(id, false), deletes(kept)] {
        approver.cannot(command).await;
    }
    for command in [
        yes(kept),
        no(kept, REASON),
        takes_back(id),
        takes_back(kept),
    ] {
        asker.cannot(command).await;
    }
    // The same person with another workspace in the path.
    let stranger = sari.in_workspace(outsider.workspace, sari.id);
    let (status, _) = stranger.post(&batch(vec![yes(kept)])).await;
    assert_eq!(status, 404);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_owns_the_company_learns_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    nothing_leaks(&world, &world.dewi, &world.budi, &world.rani).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_admin_learns_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let access = Command::SetAccess {
        member: dewi.id,
        to: Access::Admin,
        only_if: None,
    };
    rani.act(access).await;
    nothing_leaks(&world, rani, &world.budi, dewi).await;
}

/// Section 120.
#[sqlx::test(migrator = "MIGRATOR")]
async fn files_of_a_request_are_for_those_who_have_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let of_message = dewi.upload_text("pesan.txt").await;
    let of_budi = budi.task_file("budi.pdf").await;
    let (one, other) = (
        dewi.task_file("satu.pdf").await,
        dewi.task_file("dua.pdf").await,
    );
    let with = |files: &[FileId]| NewApproval {
        files: files.to_vec(),
        ..new_approval(&[rani.id])
    };
    for strange in [of_message, of_budi] {
        dewi.cannot(asks(&with(&[one, strange]))).await;
    }
    dewi.refused(asks(&with(&[one, one])), INVALID).await;
    dewi.refused(asks(&with(&[one; 11])), INVALID).await;
    assert!(!rani.may_read(one).await);

    let new = with(&[other, one]);
    dewi.act(asks(&new)).await;
    for person in [rani, dewi] {
        let copy = person.copy().await;
        let files = copy.approval(new.id).unwrap().files.iter();
        assert_eq!(files.map(|it| it.id).collect::<Vec<_>>(), [other, one]);
        assert!(person.may_read(one).await);
    }
    // The owner of the file is nobody else, and a file belongs to one request.
    assert!(!budi.may_read(one).await);
    dewi.cannot(asks(&with(&[one]))).await;
    dewi.act(deletes(new.id)).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn another_company_can_have_the_same_number(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, sari) = (&world.rani, &world.dewi, &world.sari);
    let new = new_approval(&[rani.id]);
    dewi.act(asks(&new)).await;
    // Sari is alone, so nobody there can be asked, whatever number they have.
    sari.cannot(asks(&new)).await;
    let own = NewApproval {
        approvers: vec![sari.id],
        ..new.clone()
    };
    sari.refused(asks(&own), INVALID).await;
    dewi.cannot(asks(&own)).await;
    let both = "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, kind, title, note,
            is_in_order)
        SELECT m.workspace_id, a.id, m.id, now(), 'other', 'Lain', '', false
        FROM approvals a, members m WHERE m.name = 'Sari'";
    world.run(both).await;
    sari.act(withdraws(new.id, true)).await;
    let copy = dewi.copy().await;
    assert!(!copy.approval(new.id).unwrap().is_withdrawn);
    assert_eq!(sari.copy().await.approval(new.id).unwrap().title, "Lain");
    sari.act(deletes(new.id)).await;
    assert!(rani.has(new.id).await);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_makes_no_sense_is_refused(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let more = "WITH new AS (
            INSERT INTO accounts (email, name)
            SELECT 'orang' || n || '@banyak.test', 'Orang' FROM generate_series(1, 20) n
            RETURNING id
        ) INSERT INTO members (workspace_id, account_id, name)
        SELECT m.workspace_id, new.id, 'Orang' FROM new, members m WHERE m.name = 'Rani'";
    world.run(more).await;
    let many = "SELECT id FROM members WHERE name = 'Orang' ORDER BY id";
    let many = sqlx::query_scalar::<_, i64>(many).fetch_all(&world.pool);
    let many = many.await.unwrap().into_iter();
    let many: Vec<_> = many.map(|it| MemberId::try_from(it).unwrap()).collect();
    assert_eq!(many.len(), limits::APPROVERS);

    let umum = dewi.channel("umum").await;
    let day = |day| Day::new(day).unwrap();
    let was = [world.number(STORED).await, world.number(LAST).await];
    let wrong: [Spoil; 14] = [
        |it| it.title = String::new(),
        |it| it.title = " \n\t ".to_owned(),
        |it| it.title = "é".repeat(limits::APPROVAL_TITLE + 1),
        |it| it.title = "a\0".to_owned(),
        |it| it.note = "é".repeat(limits::APPROVAL_NOTE + 1),
        |it| it.note = "a\0".to_owned(),
        |it| it.what = ApprovalKind::Purchase { amount: 0 },
        |it| it.what = ApprovalKind::Purchase { amount: -1 },
        |it| it.what = ApprovalKind::Purchase { amount: i64::MIN },
        |it| {
            it.what = ApprovalKind::Leave {
                from: Day::new(20_001).unwrap(),
                to: Day::new(20_000).unwrap(),
                leave: None,
            };
        },
        |it| it.approvers.clear(),
        |it| it.approvers.push(it.approvers[0]),
        // Later ones are looked at as well.
        |it| it.approvers.extend([it.approvers[0], it.approvers[0]]),
        |it| it.title = "\u{a0}".to_owned(),
    ];
    for spoil in wrong {
        let mut new = with_card(&[rani.id], umum).1;
        spoil(&mut new);
        dewi.refused(asks(&new), INVALID).await;
    }
    for approvers in [
        [&many[..], &[rani.id]].concat(),
        vec![dewi.id],
        vec![rani.id, dewi.id],
    ] {
        dewi.refused(asks(&with_card(&approvers, umum).1), INVALID)
            .await;
    }
    let unknown = NewApproval {
        what: ApprovalKind::Unknown,
        ..new_approval(&[rani.id])
    };
    dewi.refused(asks(&unknown), UNSUPPORTED).await;
    // Days that are none do not even arrive.
    let leave = NewApproval {
        what: ApprovalKind::Leave {
            from: day(20_000),
            to: day(20_000),
            leave: None,
        },
        ..new_approval(&[rani.id])
    };
    let sent = serde_json::to_string(&batch(vec![asks(&leave)])).unwrap();
    let path = inupm_protocol::http::commands(dewi.workspace);
    for spoiled in ["-1", "100001", "1.5", "null"] {
        let body = sent.replace("20000", spoiled);
        let request = dewi.request(reqwest::Method::POST, &path).body(body);
        assert_eq!(request.send().await.unwrap().status(), 400, "{spoiled}");
    }
    nothing_changed(&world, was).await;

    // The most of everything, cleaned like everywhere else.
    let title = "é".repeat(limits::APPROVAL_TITLE - 2);
    let most = NewApproval {
        title: format!("  {title} \n a "),
        note: format!(" {}\n", "é\n".repeat(limits::APPROVAL_NOTE / 2 - 1)),
        what: ApprovalKind::Purchase { amount: i64::MAX },
        is_in_order: true,
        ..new_approval(&many)
    };
    for new in [&most, &leave] {
        dewi.act(asks(new)).await;
    }
    let copy = dewi.copy().await;
    let held = copy.approval(most.id).unwrap();
    assert_eq!(held.title, format!("{title} a"));
    assert_eq!(held.note, most.note.trim());
    let people: Vec<_> = held.approvers.iter().map(|it| it.member).collect();
    assert_eq!((people, held.what), (many, most.what));
    assert_eq!(copy.approval(leave.id).unwrap().what, leave.what);

    // A no says why.
    let id = dewi.asks(new_approval(&[rani.id, budi.id])).await;
    for reason in ["", " \n ", "a\0", &"é".repeat(limits::APPROVAL_REASON + 1)] {
        rani.refused(no(id, reason), INVALID).await;
    }
    let too_long = Command::AnswerApproval {
        approval: id,
        is_yes: true,
        reason: "a".repeat(limits::APPROVAL_REASON + 1),
    };
    rani.refused(too_long, INVALID).await;
    let reason = "é".repeat(limits::APPROVAL_REASON);
    rani.act(no(id, &format!(" {reason}\n"))).await;
    let copy = dewi.copy().await;
    let answer = copy.approval(id).unwrap().approvers[0].answer.as_ref();
    assert_eq!(answer.unwrap().reason, reason);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_is_left_out_without_a_word(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = dewi.channel("umum").await;
    let old = dewi.asks(new_approval(&[rani.id, budi.id])).await;
    let turns = dewi.asks(in_turn(&[rani.id, budi.id])).await;
    let of_budi = budi.asks(in_turn(&[dewi.id, rani.id])).await;
    budi.act(yes(old)).await;
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    let nobody = MemberId::new(987_654).unwrap();
    let was = [world.number(STORED).await, world.number(LAST).await];
    for gone in [budi.id, nobody, world.sari.id] {
        dewi.cannot(asks(&with_card(&[rani.id, gone], umum).1))
            .await;
    }
    // Neither does a batch leave something of what came before.
    let commands = vec![
        says(message_id(), umum, "Halo"),
        asks(&with_card(&[rani.id], umum).1),
        asks(&with_card(&[budi.id], umum).1),
    ];
    let answer = dewi.send(&batch(commands)).await;
    assert!(matches!(answer.outcome, Outcome::Refused(it) if it.command == 2));
    nothing_changed(&world, was).await;

    // The answer of whoever left stays, and what waits for them can be withdrawn.
    let mut rows = rani.inbox().await;
    rani.act(yes(old)).await;
    rani.act(yes(turns)).await;
    let copy = dewi.copy().await;
    assert_eq!(answers(copy.approval(old).unwrap()), [Some(true); 2]);
    assert_eq!(answers(copy.approval(turns).unwrap()), [Some(true), None]);
    dewi.act(withdraws(turns, true)).await;
    dewi.act(withdraws(turns, false)).await;

    // Whoever asked left: the others go on, and nobody can withdraw it.
    dewi.act(yes(of_budi)).await;
    rani.cannot(withdraws(of_budi, true)).await;
    rani.cannot(deletes(of_budi)).await;
    rows.0
        .follow_to(&mut rows.1, rani.snapshot().await.seq)
        .await;
    rows.0.must_match(rani).await;
    let item = rows.0.item_about(of_budi).unwrap();
    assert_eq!((item.reason, item.from), (InboxReason::Approval, budi.id));
    rani.act(no(of_budi, "Ramai")).await;

    // Back again, everything is as it is now, and it is still their turn.
    rani.act(Command::RestoreMember { member: budi.id }).await;
    let (copy, _live) = budi.inbox().await;
    copy.must_match(budi).await;
    let own = copy.approval(of_budi).unwrap();
    assert_eq!(answers(own), [Some(true), Some(false)]);
    // What came while he was away waits in his inbox.
    let told = [
        (turns, InboxReason::Approval, dewi.id),
        (of_budi, InboxReason::Answered, rani.id),
    ];
    for (id, reason, from) in told {
        let item = copy.item_about(id).unwrap();
        assert_eq!(
            (item.reason, item.from, item.is_read),
            (reason, from, false)
        );
    }
    budi.act(yes(turns)).await;
    assert!(!is_waiting(budi.copy().await.approval(turns).unwrap()));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_card_stands_only_where_one_may_write(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let keuangan = rani.channel("keuangan").await;
    let notices = rani.make_channel("info", false, &[dewi.id]).await;
    let old = rani.make_channel("lama", false, &[dewi.id]).await;
    let posting = ChannelField::Posting {
        value: Posting::Managers,
    };
    rani.act(sets_channel(notices, posting)).await;
    let is_archived = true;
    rani.act(sets_channel(old, ChannelField::Archived { is_archived }))
        .await;
    let root = rani.say(umum, "Halo").await;
    let reply = message_id();
    let echo = message_id();
    let mut replying = replies(reply, umum, root);
    replying.echo = Some(echo);
    rani.act(Command::SendMessage(replying)).await;
    let gone = rani.say(umum, "Hilang").await;
    rani.act(Command::DeleteMessage { message: gone }).await;

    let at = |id, conversation, thread| NewApproval {
        card: Some(ApprovalCard {
            id,
            conversation,
            thread,
        }),
        ..new_approval(&[budi.id])
    };
    let was = [world.number(STORED).await, world.number(LAST).await];
    for refused in [
        at(message_id(), notices, None),
        at(message_id(), old, None),
        at(message_id(), conversation_id(), None),
        // Taken, whatever has it.
        at(root, umum, None),
        at(reply, umum, None),
        at(echo, umum, None),
        at(gone, umum, None),
        // Not a thread, not there, somewhere else, or gone.
        at(message_id(), umum, Some(reply)),
        at(message_id(), umum, Some(message_id())),
        at(message_id(), keuangan, Some(root)),
        at(message_id(), umum, Some(gone)),
    ] {
        dewi.cannot(asks(&refused)).await;
    }
    let hidden = NewApproval {
        approvers: vec![dewi.id],
        ..at(message_id(), keuangan, None)
    };
    budi.cannot(asks(&hidden)).await;
    nothing_changed(&world, was).await;

    // Rani manages one of them. An approver need not see the place.
    let mut all = Everyone::new(&world).await;
    let card = message_id();
    let id = rani.asks(at(card, notices, None)).await;
    let answer = message_id();
    let threaded = dewi.asks(at(answer, umum, Some(root))).await;
    let private = dewi.asks(at(message_id(), keuangan, None)).await;
    all.now().await;
    let copy = all.copy(dewi);
    assert!(copy.message(card).unwrap().asks_approval && copy.approval(id).is_none());
    let copy = all.copy(budi);
    assert_eq!(copy.approval(id).unwrap().card, Some(card));
    let number = copy.approval(private).unwrap().card.unwrap();
    assert!(copy.message(number).is_none());
    let page = dewi
        .look_up(Load::Latest {
            lane: thread(umum, root),
        })
        .await;
    let shown = page.records.iter().find_map(|it| match it {
        Record::Message(it) if it.id == answer => Some(it.clone()),
        _ => None,
    });
    let shown = shown.expect("it is in the thread");
    assert!(shown.asks_approval);
    let place = ReplyPlace {
        thread: root,
        echo: None,
    };
    assert_eq!(shown.reply, Some(place));

    // One card for one request, and one request for one number.
    dewi.cannot(asks(&at(answer, umum, None))).await;
    let same = NewApproval {
        id: threaded,
        ..at(message_id(), umum, None)
    };
    dewi.cannot(asks(&same)).await;

    // Otherwise it is a message like any other, but nothing to pass on.
    dewi.act(reacts(card, "👍", true)).await;
    dewi.reply(notices, card).await;
    rani.act(Command::PinMessage { message: card }).await;
    dewi.cannot(Command::DeleteMessage { message: card }).await;
    for person in [rani, dewi] {
        person
            .cannot(Command::SendMessage(passes_on(umum, card)))
            .await;
    }
    // With words of its own only those go on.
    let edit = |body: &str| Command::EditMessage {
        message: card,
        body: body.to_owned(),
    };
    rani.act(edit("Tolong ya")).await;
    let passed = passes_on(umum, card);
    let passed_id = passed.id;
    dewi.act(Command::SendMessage(passed)).await;
    rani.act(edit("")).await;
    all.now().await;
    let shown = all.copy(budi).message(passed_id).unwrap();
    assert!(!shown.asks_approval);
    assert_eq!(shown.quote.as_ref().unwrap().body, "Tolong ya");
    rani.act(Command::DeleteMessage { message: card }).await;
    all.now().await;
    assert_eq!(all.copy(budi).approval(id).unwrap().card, Some(card));
    let deleted = all.copy(dewi).message(card).unwrap();
    assert!(!deleted.asks_approval);
    rani.act(Command::RestoreMessage { message: card }).await;
    all.now().await;
    assert!(all.copy(dewi).message(card).unwrap().asks_approval);

    // In a conversation that two people made at the same time.
    let known = rani.start(&[dewi.id]).await;
    let made = conversation_id();
    let commands = vec![
        Command::StartChat {
            id: made,
            members: vec![rani.id],
        },
        asks(&at(message_id(), made, None)),
    ];
    let answer = dewi.send(&batch(commands)).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    all.now().await;
    let in_chat = all.copy(rani).messages();
    let mut in_chat = in_chat.iter().filter(|it| it.conversation == known);
    assert!(in_chat.next().unwrap().asks_approval);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_must_be_one_to_share(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = dewi.project("Gudang").await;
    let own = "SELECT id FROM projects WHERE keeper_id = (SELECT id FROM members
        WHERE name = 'Dewi')";
    let own = u64::try_from(world.number(own).await).unwrap();
    let own = inupm_protocol::ProjectId::new(own).unwrap();
    let mine = dewi.plan(own, "Gaji").await;
    let theirs = rani.plan(rani.project("Pribadi").await, "Gaji").await;
    let gone = dewi.plan(gudang, "Lama").await;
    dewi.act(Command::DeleteTask { task: gone }).await;
    let shared = dewi.plan(gudang, "Rak").await;
    world.make_guest(budi).await;
    let was = [world.number(STORED).await, world.number(LAST).await];
    for task in [mine, theirs, gone, task_id()] {
        dewi.cannot(asks(&with_task(&[rani.id], task))).await;
    }
    budi.cannot(asks(&with_task(&[rani.id], shared))).await;
    nothing_changed(&world, was).await;

    // The number stays, whether someone sees the task or not, and after it is
    // deleted.
    let id = dewi.asks(with_task(&[budi.id], shared)).await;
    dewi.act(Command::DeleteTask { task: shared }).await;
    let copy = budi.copy().await;
    assert!(copy.task(shared).is_none());
    assert_eq!(copy.approval(id).unwrap().task, Some(shared));
    // A guest is a member too.
    budi.asks(new_approval(&[rani.id])).await;
    budi.act(yes(id)).await;
}
