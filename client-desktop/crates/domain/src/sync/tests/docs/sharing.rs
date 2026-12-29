//! Documents in messages and in the inbox.

use super::*;
use crate::{Destination, DocCommentId, InboxList, InboxReason, Message, Query};

const ALL: [u64; 3] = [RANI, DEWI, BUDI];

fn office() -> (Server, [Client; 3]) {
    at(0);
    let mut server = Server::with_docs();
    let mut all = ALL.map(|me| Client::new(me, &server));
    meet(&mut server, &mut all);
    (server, all)
}

fn meet(server: &mut Server, clients: &mut [Client; 3]) {
    settle(server, &mut clients.each_mut());
}

fn last(client: &Client) -> &Message {
    let messages = &client.chat(GENERAL).messages;
    messages.last().expect("one was said")
}

const GENERAL_CHAT: Destination = Destination::Conversation(chat(GENERAL));

#[test]
fn only_those_who_see_a_document_learn_its_name() {
    let (mut server, mut all) = office();
    let id = all[0].begin(DocHome::Channel(chat(MONEY)), "Gaji Budi", "angka");
    all[0].act(|it| it.share_doc(id, GENERAL_CHAT, ""));
    meet(&mut server, &mut all);
    for client in &all[..2] {
        let doc = last(client).doc.as_ref().expect("a document");
        assert_eq!(
            (doc.id, &*doc.title, doc.is_unseen()),
            (id, "Gaji Budi", false)
        );
    }
    let budi = &mut all[2];
    let message = last(budi);
    assert!(message.doc.as_ref().is_some_and(|it| it.is_unseen()));
    assert!(!format!("{message:?}").contains("Gaji"));
    assert_eq!(message.text(), "");
    // Without words of its own there is nothing to pass on.
    let path = budi.chat(GENERAL).id;
    let path = crate::MessagePath {
        chat: path,
        parent: None,
        id: message.id,
    };
    assert!(budi.root.quote_of(path).is_none());
    let copy = String::from_utf8(budi.replica.to_bytes().expect("a file")).expect("text");
    assert!(!copy.contains("Gaji"));

    // Whoever sees it shares it again.
    let quote = all[1].root.quote_of(path).expect("it shows a document");
    assert!(quote.body.is_empty());
    let money = Destination::Conversation(chat(MONEY));
    let sent = all[1].act(|it| it.forward(quote, money, "lihat ini"));
    assert!(sent.is_some());
    meet(&mut server, &mut all);
    let messages = &all[0].chat(MONEY).messages;
    let passed = messages.last().expect("it");
    assert_eq!(passed.doc.as_ref().map(|it| it.id), Some(id));

    // Who leaves the home loses it, and the message stays.
    all[0].act(|it| it.remove_person(chat(MONEY), MemberId(DEWI)));
    meet(&mut server, &mut all);
    assert!(last(&all[1]).doc.as_ref().is_some_and(|it| it.is_unseen()));
}

#[test]
fn a_message_still_names_a_document_that_is_deleted() {
    let (mut server, mut all) = office();
    let id = all[0].begin(HOME, "Panduan", "isi");
    all[0].act(|it| it.share_doc(id, GENERAL_CHAT, "baca ya"));
    all[0].act(|it| it.write_doc(id, "Panduan baru", "isi"));
    meet(&mut server, &mut all);
    all[1].act(|it| it.delete_doc(id));
    meet(&mut server, &mut all);
    for client in &all {
        let message = last(client);
        let doc = message.doc.as_ref().expect("a document");
        assert!(doc.title.starts_with("Panduan") && client.root.doc(id).is_none());
        assert_eq!(&*message.body, "baca ya");
    }
}

#[test]
fn a_document_that_nobody_else_sees_is_not_shared() {
    let (_, mut all) = office();
    let own = all[0].begin(DocHome::Project(ProjectId(OWN)), "Rencana", "");
    let path = all[0].act(|it| it.share_doc(own, GENERAL_CHAT, "lihat"));
    assert!(path.is_none());
}

#[test]
fn documents_are_found_without_the_server() {
    let (mut server, mut all) = office();
    let id = all[0].begin(HOME, "Panduan", "Timbangan ada di rak kiri");
    meet(&mut server, &mut all);
    let found = all[2].root.find_docs(None, &Query::new("timbangan"));
    assert_eq!(found.iter().map(|it| it.id).collect::<Vec<_>>(), [id]);
}

// The inbox

fn reasons(client: &mut Client, server: &mut Server) -> Vec<(InboxReason, u64)> {
    client.act(|it| it.look_at(InboxList::ALL.map(OnScreen::Inbox).to_vec()));
    client.settle(server);
    let items = client.root.inbox();
    let mut items: Vec<_> = items.collect();
    items.sort_by_key(|it| it.id);
    items.iter().map(|it| (it.reason, it.from.0)).collect()
}

fn comment(client: &mut Client, id: DocId, body: &str) -> DocCommentId {
    let said = client.act(|it| it.comment_doc(id, None, body));
    said.expect("may write")
}

#[test]
fn the_inbox_says_what_was_said_about_a_document() {
    let (mut server, mut all) = office();
    let id = all[0].begin(HOME, "Panduan", "isi");
    meet(&mut server, &mut all);
    let said = comment(&mut all[1], id, "bagus, @Budi");
    assert_eq!(reasons(&mut all[1], &mut server), []);
    meet(&mut server, &mut all);
    assert_eq!(
        reasons(&mut all[0], &mut server),
        [(InboxReason::DocComment, DEWI)]
    );
    assert_eq!(
        reasons(&mut all[2], &mut server),
        [(InboxReason::Mention, DEWI)]
    );
    for (client, tasks) in all.iter().zip([0, 0, 0]) {
        assert_eq!(client.root.inbox_part(InboxList::Tasks).rows, tasks);
    }
    let words = |client: &Client| {
        let item = *client.root.inbox().next().expect("one");
        let crate::InboxSource::DocComment(doc, comment) = item.source else {
            panic!("about something else: {item:?}");
        };
        client
            .root
            .doc_words(doc, comment, (item.from, item.at))
            .expect("it is here")
    };
    assert_eq!(&*words(&all[0]), "bagus, @Budi");

    at(3);
    all[0].act(|it| it.answer_doc_comment(id, said, "terima kasih"));
    meet(&mut server, &mut all);
    assert_eq!(
        reasons(&mut all[1], &mut server),
        [(InboxReason::Reply, RANI)]
    );
    assert_eq!(&*words(&all[1]), "terima kasih");

    assert!(all[0].act(|it| it.read_doc(id)));
    meet(&mut server, &mut all);
    assert_eq!(all[0].root.inbox_part(InboxList::All).unread, 0);

    // It goes with the comment, and with the document.
    all[1].act(|it| it.delete_doc_comment(id, said));
    meet(&mut server, &mut all);
    for client in &mut all {
        assert_eq!(reasons(client, &mut server), []);
    }
    all[1].act(|it| it.return_doc_comment(id, said));
    meet(&mut server, &mut all);
    assert_eq!(all[2].root.inbox().count(), 1);
    all[2].act(|it| it.delete_doc(id));
    assert_eq!(all[2].root.inbox().count(), 0, "at once");
    meet(&mut server, &mut all);
    assert_eq!(all[0].root.inbox().count(), 0);
}

#[test]
fn a_comment_is_told_once() {
    let (mut server, mut all) = office();
    let id = all[0].begin(HOME, "Panduan", "isi");
    meet(&mut server, &mut all);
    let tell = |client: &mut Client| {
        client.save_copy();
        client.replica.tell(&mut client.root);
        let news = client.root.take_arrivals();
        news.iter().map(|it| it.reason).collect::<Vec<_>>()
    };
    tell(&mut all[0]);
    comment(&mut all[1], id, "bagus");
    meet(&mut server, &mut all);
    assert_eq!(tell(&mut all[0]), [Some(InboxReason::DocComment)]);
    assert!(tell(&mut all[0]).is_empty() && tell(&mut all[1]).is_empty());
}
