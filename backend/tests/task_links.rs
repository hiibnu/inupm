//! What messages say about tasks. Section 42 of the contract.
#![cfg(debug_assertions)]

mod common;

use common::{work::*, *};
use inupm_protocol::{
    ChannelField, Command, ConversationId, Load, Message, MessageContent, MessageId, NewMessage,
    Outcome, ProjectId, Repeat, TaskId, TaskName, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn belongs(channel: ConversationId, project: Option<ProjectId>) -> Command {
    sets_channel(channel, ChannelField::Project { value: project })
}

async fn message(person: &Person, id: MessageId) -> Message {
    let messages = vec![id];
    let mut copy = person.copy().await;
    let mut live = person.follow(&copy).await;
    copy.load(&mut live, Load::Messages { messages }).await;
    copy.message(id).expect("they see it").clone()
}

async fn link_of(person: &Person, id: MessageId) -> Option<TaskId> {
    message(person, id).await.task.map(|it| it.task)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_message_is_about_one_task(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let [one, two] = [
        rani.plan(gudang, "Satu").await,
        rani.plan(gudang, "Dua").await,
    ];
    let said = budi.say(umum, "Rak roboh").await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let last = dewi.act(links(said, Some(one))).await;
    assert_eq!(dewi.act(links(said, Some(one))).await, last);
    copy.follow_to(&mut live, last).await;
    let link = copy.message(said).unwrap().task.clone().unwrap();
    assert_eq!((link.task, link.project, link.was), (one, gudang, None));
    assert!(!copy.message(said).unwrap().shares_task);
    let last = rani.act(moves(one, gudang, toko)).await;
    copy.follow_to(&mut live, last).await;
    let link = copy.message(said).unwrap().task.clone().unwrap();
    assert_eq!(link.project, toko);
    copy.must_match(budi).await;

    // Only if it is still as it was, and a deleted task counts as none.
    dewi.act(links_if(said, Some(two), None)).await;
    dewi.act(links_if(said, None, Some(two))).await;
    assert_eq!(link_of(budi, said).await, Some(one));
    rani.act(Command::DeleteTask { task: one }).await;
    dewi.act(links_if(said, Some(two), None)).await;
    assert_eq!(link_of(budi, said).await, Some(two));
    dewi.act(links_if(said, None, Some(two))).await;
    assert_eq!(link_of(budi, said).await, None);
    rani.act(Command::RestoreTask { task: one }).await;

    // Two make a task of one message at once: both tasks, and one link.
    let make = |title| {
        let new = new_task(gudang, title, dewi.id);
        let id = new.id;
        let link = links_if(said, Some(id), None);
        (id, batch(vec![Command::CreateTask(new), link]))
    };
    let [(a, first), (b, second)] = [make("Rani"), make("Dewi")];
    let answers = tokio::join!(rani.send(&first), dewi.send(&second));
    assert_eq!(accepted(&[answers.0, answers.1]), 2);
    let link = link_of(budi, said).await.unwrap();
    assert!(link == a || link == b);
    assert!(budi.sees_task(a).await && budi.sees_task(b).await);
    // Taking it back after someone else linked it to another one.
    dewi.act(links(said, Some(one))).await;
    rani.act(links_if(said, None, Some(link))).await;
    assert_eq!(link_of(budi, said).await, Some(one));

    // It comes and goes with the message, and is not passed on.
    let passed = passes_on(umum, said);
    let id = passed.id;
    dewi.act(Command::SendMessage(passed)).await;
    assert_eq!(link_of(budi, id).await, None);
    budi.act(Command::DeleteMessage { message: said }).await;
    rani.refused(links(said, None), UNAVAILABLE).await;
    budi.act(Command::RestoreMessage { message: said }).await;
    assert_eq!(link_of(rani, said).await, Some(one));

    // What cannot be linked.
    rani.act(belongs(umum, Some(gudang))).await;
    let copy = rani.copy().await;
    let own = copy.projects().find(|it| it.is_private).unwrap().id;
    let hidden = rani.plan(own, "rahasia").await;
    let shared = shares(umum, one);
    let card = shared.id;
    rani.act(Command::SendMessage(shared)).await;
    let line = copy
        .messages()
        .into_iter()
        .find(|it| matches!(it.content, MessageContent::Line { .. }))
        .map(|it| it.id);
    let tries = [
        (rani, said, Some(hidden)),
        (dewi, said, Some(hidden)),
        (dewi, said, Some(task_id())),
        (dewi, message_id(), Some(one)),
        (rani, card, Some(two)),
        (rani, card, None),
    ];
    for (person, message, task) in tries {
        person.refused(links(message, task), UNAVAILABLE).await;
    }
    let line = line.expect("the channel began with one");
    rani.refused(links(line, Some(one)), UNAVAILABLE).await;
    rani.act(archives(toko, true)).await;
    rani.refused(links(said, Some(one)), UNAVAILABLE).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_is_shown_in_a_message(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let toko = rani.make_project("Toko", "TK").await;
    let task = rani.plan(toko, "Hadiah besar").await;
    world.make_guest(budi).await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let new = shares(umum, task);
    let card = new.id;
    let last = rani.act(Command::SendMessage(new)).await;
    copy.follow_to(&mut live, last).await;
    // Budi is told that there is something, and nothing of what it is.
    let held = copy.message(card).unwrap();
    assert!(held.shares_task && held.task.is_none());
    for word in [
        "Hadiah",
        "TK-",
        &task.get().to_string(),
        &toko.get().to_string(),
    ] {
        assert!(!live.heard.contains(word), "{word}");
    }
    let was = message(dewi, card).await.task.unwrap().was;
    let name = TaskName {
        key: "TK-1".to_owned(),
        title: "Hadiah besar".to_owned(),
    };
    assert_eq!(was, Some(name.clone()));
    // What it was called stays, whatever it is called now.
    rani.act(sets(task, title("Hadiah kecil"))).await;
    assert_eq!(message(dewi, card).await.task.unwrap().was, Some(name));
    copy.follow_to(&mut live, rani.say_seq(umum).await).await;
    let last = rani.act(belongs(umum, Some(toko))).await;
    copy.follow_to(&mut live, last).await;
    copy.must_match(budi).await;
    assert!(message(budi, card).await.task.is_some());
    let last = rani.act(belongs(umum, None)).await;
    copy.follow_to(&mut live, last).await;
    copy.must_match(budi).await;
    assert!(message(budi, card).await.task.is_none());
    budi.refused(Command::SendMessage(shares(umum, task)), UNAVAILABLE)
        .await;
    dewi.refused(Command::SendMessage(shares(umum, task_id())), UNAVAILABLE)
        .await;

    // Passed on by someone who sees it, it is shown again. Otherwise only the
    // words go on, and without any there is nothing.
    let pass = passes_on(umum, card);
    let again = pass.id;
    dewi.act(Command::SendMessage(pass)).await;
    let passed = message(dewi, again).await;
    assert_eq!(passed.task.unwrap().was.unwrap().title, "Hadiah kecil");
    budi.refused(Command::SendMessage(passes_on(umum, card)), UNAVAILABLE)
        .await;
    let spoken = NewMessage {
        body: "Lihat ini".to_owned(),
        ..shares(umum, task)
    };
    let id = spoken.id;
    rani.act(Command::SendMessage(spoken)).await;
    let pass = passes_on(umum, id);
    let only_words = pass.id;
    budi.act(Command::SendMessage(pass)).await;
    let passed = message(dewi, only_words).await;
    assert!(!passed.shares_task && passed.task.is_none());
    assert_eq!(passed.quote.unwrap().body, "Lihat ini");
    // Its words can go.
    let empties = |message| Command::EditMessage {
        message,
        body: String::new(),
    };
    rani.act(empties(id)).await;
    assert!(message(dewi, id).await.shares_task);

    // A deleted task leaves its name, and one in an archived project is shown.
    rani.act(archives(toko, true)).await;
    rani.act(Command::SendMessage(shares(umum, task))).await;
    rani.act(archives(toko, false)).await;
    rani.act(Command::DeleteTask { task }).await;
    let left = message(dewi, card).await;
    assert_eq!(left.task.unwrap().was.unwrap().key, "TK-1");
    rani.refused(Command::SendMessage(shares(umum, task)), UNAVAILABLE)
        .await;
    rani.act(Command::RestoreTask { task }).await;

    // Never a private one, whichever is first.
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    let hidden = rani.plan(own, "rahasia").await;
    rani.refused(Command::SendMessage(shares(umum, hidden)), UNAVAILABLE)
        .await;
    rani.refused(moves(task, toko, own), UNAVAILABLE).await;
    let said = dewi.say(umum, "Tentang itu").await;
    for is_first in [true, false] {
        let task = rani.plan(toko, "Balapan").await;
        let link = (dewi, links(said, Some(task)));
        let hide = (rani, moves(task, toko, own));
        let answers = if is_first {
            at_once(&world, link, hide).await
        } else {
            at_once(&world, hide, link).await
        };
        assert_eq!(answers[0].outcome, Outcome::Accepted);
        assert_eq!(answers[1].outcome, refused(UNAVAILABLE));
    }
    // A deleted message does not hold it, and does not name it afterwards.
    let task = rani.plan(toko, "Nanti").await;
    let new = shares(umum, task);
    let card = new.id;
    dewi.act(Command::SendMessage(new)).await;
    dewi.act(Command::DeleteMessage { message: card }).await;
    rani.act(moves(task, toko, own)).await;
    dewi.act(Command::RestoreMessage { message: card }).await;
    let left = message(rani, card).await;
    assert!(left.shares_task && left.task.is_none());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn talk_is_only_what_one_sees(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let secret = rani.make_channel("rapat", true, &[dewi.id]).await;
    let [task, other] = [
        rani.plan(gudang, "Rak").await,
        rani.plan(toko, "Kasir").await,
    ];
    let mut said = Vec::new();
    for nth in 0..23 {
        let place = if nth % 10 == 9 { secret } else { umum };
        let id = dewi.say(place, &format!("Kata {nth}")).await;
        dewi.act(links(id, Some(task))).await;
        said.push(id);
    }
    let root = dewi.say(umum, "Induk").await;
    let reply = budi.reply(umum, root).await;
    budi.act(links(reply, Some(task))).await;
    dewi.act(links(root, Some(other))).await;
    world.make_guest(budi).await;
    let talk = |before| Load::Talk { task, before };
    assert_eq!(budi.look_up(talk(None)).await.messages, []);
    let page = budi.look_up(Load::TasksIn { conversation: umum }).await;
    assert_eq!(page.tasks, []);
    rani.act(belongs(umum, Some(gudang))).await;

    // He does not see that it is about something, so it is not taken over.
    budi.act(links_if(root, Some(task), None)).await;
    assert_eq!(link_of(budi, root).await, None);
    assert_eq!(link_of(dewi, root).await, Some(other));
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let page = copy.load(&mut live, talk(None)).await;
    assert_eq!(
        (page.messages.len(), page.count),
        (limits::TALK_PAGE, Some(24))
    );
    assert_eq!(page.messages[..2], [reply, said[22]]);
    // The head of the thread is there, and not one of them.
    let has = |id| {
        page.records
            .iter()
            .any(|it| it.key() == inupm_protocol::RecordKey::Message { id })
    };
    assert!(has(root) && has(reply) && !page.messages.contains(&root));
    let before = page.messages.last().copied();
    let rest = copy.load(&mut live, talk(before)).await;
    assert_eq!((rest.messages.len(), rest.count), (4, None));
    let mut all = [page.messages.clone(), rest.messages].concat();
    all.dedup();
    assert_eq!(all.len(), 24);
    // Budi hears of neither the two messages nor that there are any.
    let page = budi.look_up(talk(None)).await;
    assert_eq!(page.count, Some(22));
    assert!(
        page.messages
            .iter()
            .all(|it| *it != said[9] && *it != said[19])
    );
    assert_eq!(budi.look_up(talk(Some(said[9]))).await.messages, []);
    let page = budi.look_up(Load::TasksIn { conversation: umum }).await;
    assert_eq!(page.tasks, [task], "the other one is out of his sight");
    let page = budi
        .look_up(Load::TasksIn {
            conversation: secret,
        })
        .await;
    assert_eq!(page.tasks, []);
    let page = dewi.look_up(Load::TasksIn { conversation: umum }).await;
    assert_eq!(page.tasks.len(), 2);
    dewi.act(Command::DeleteTask { task }).await;
    assert_eq!(dewi.look_up(talk(None)).await.messages, []);
    let page = dewi.look_up(Load::TasksIn { conversation: umum }).await;
    assert_eq!(page.tasks, [other]);
    let foreign = world.sari.look_up(talk(None)).await;
    assert!(foreign.messages.is_empty() && foreign.count.is_none());

    // The next task of a series is told of only as long as it is in sight.
    let task = dewi.plan(gudang, "Rutin").await;
    dewi.act(repeats(task, Some(Repeat::Day))).await;
    dewi.finish(task).await;
    let next = dewi.next_of(task).await.unwrap();
    dewi.act(moves(next, gudang, toko)).await;
    assert_eq!(budi.see(task).await.details.next, None);
}
