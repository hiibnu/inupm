//! Section 49 as one table: what happens, and who hears of it for which reason.
//! Every line goes through the server, and what each person sees goes through
//! the rules of the domain, which must say the same.

use super::*;
use crate::{
    CommentId, Due, InboxReason, InboxSource, MemberId, MessageId, Moment, Presence, ReactionKind,
    TaskId, sync::tests::at,
};
use InboxReason::{Assigned, Comment, Mention, Overdue, Reaction, Reply};

/// For Rani, Dewi, and Budi.
type Hears = [Option<InboxReason>; 3];

const NOBODY: Hears = [None; 3];

struct Scene {
    server: Server,
    clients: [Client; 4],
    before: [usize; 3],
}

impl Scene {
    fn new() -> Self {
        let (server, clients) = company();
        let before = [0; 3];
        Self {
            server,
            clients,
            before,
        }
    }

    fn by(&mut self, id: u64) -> &mut Client {
        let ix = [RANI, 0, DEWI, BUDI].iter().position(|it| *it == id);
        &mut self.clients[ix.expect("one of them")]
    }

    fn meet(&mut self) {
        meet(&mut self.server, &mut self.clients);
    }

    /// What was said until now is no news.
    fn begin(&mut self) {
        self.meet();
        self.before = [RANI, DEWI, BUDI].map(|it| self.server.ever_told(it));
    }

    fn say(&mut self, who: u64, body: &str) -> MessageId {
        let client = self.by(who);
        client.say(GENERAL, body);
        client.find(GENERAL, body)
    }

    fn task(&mut self, by: u64, owner: u64) -> TaskId {
        let mut new = draft("Hitung", STORE);
        new.owner = MemberId(owner);
        let task = self.by(by).act(|it| it.create_task(&new));
        self.meet();
        task.expect("a task")
    }

    fn comment(&mut self, by: u64, task: TaskId, answers: Option<CommentId>, body: &str) {
        let client = self.by(by);
        client.act(|it| it.look_at(vec![OnScreen::Task(task)]));
        self.meet();
        let done = self.by(by).act(|it| it.answer_comment(task, answers, body));
        assert!(done);
    }

    fn last_comment(&mut self, task: TaskId) -> CommentId {
        let client = self.by(RANI);
        client.act(|it| it.look_at(vec![OnScreen::Task(task)]));
        self.meet();
        let task = self.by(RANI).root.task(task).expect("it");
        task.comments.last().expect("one").id
    }

    /// Who was told something since, and that the domain says the same.
    fn check(&mut self, what: &str, wanted: Hears) {
        self.meet();
        for (ix, who) in [RANI, DEWI, BUDI].into_iter().enumerate() {
            let mut items = self.server.items(who);
            items.sort_by_key(|it| it.raised);
            let count = self.server.ever_told(who) - self.before[ix];
            let client = self.by(who);
            assert!(count <= 1, "{what}: one item for one thing");
            let shown = client.root.inbox.iter().map(|it| it.reason);
            assert_eq!(shown.count(), items.len(), "{what}: all of it is shown");
            let last = items.last().filter(|_| count == 1);
            let shown = last.and_then(|it| {
                let id = crate::InboxId(it.id.get());
                client.root.inbox_item(id).copied()
            });
            let heard = shown.map(|it| it.reason);
            assert_eq!(heard, wanted[ix], "{what}: member {who}");
            if let Some(item) = shown.filter(|it| it.reason != Reaction) {
                assert_eq!(domain_says(client, item.source), heard, "{what}: {who}");
            }
        }
    }
}

/// The rules of the application without a server about the same words.
fn domain_says(client: &Client, source: InboxSource) -> Option<InboxReason> {
    let mut data = client.root.clone();
    data.id = crate::WorkspaceId(1);
    data.link = None;
    data.inbox.clear();
    match source {
        InboxSource::Message { .. } => data.note_message(source.path()?),
        InboxSource::Comment(task, id) => {
            let mut comments = data.task(task)?.comments.iter();
            if comments.all(|it| it.id != id) {
                let told = data.task(task)?.answered(id)?.clone();
                data.tasks.get_mut(task)?.comments.push(told);
            }
            data.note_comment(task, id);
        }
        // Whoever hands a task over does so in one place of the domain.
        InboxSource::Task(_) => return data.task_reason(source),
        _ => {}
    }
    data.inbox.first().map(|it| it.reason)
}

impl Workspace {
    fn task_reason(&mut self, source: InboxSource) -> Option<InboxReason> {
        let task = self.task(source.task()?)?;
        if task.due.is_none() {
            return (task.owner == self.me).then_some(Assigned);
        }
        self.note_due();
        self.inbox.first().map(|it| it.reason)
    }
}

#[test]
fn words_in_a_conversation() {
    let lines: [(&str, Hears); 9] = [
        ("halo semua", NOBODY),
        ("@Rani tolong", [Some(Mention), None, None]),
        ("@Budi dan @Budi", NOBODY),
        ("@kanal rapat", [Some(Mention), Some(Mention), None]),
        ("@channel @Rani rapat", [Some(Mention), Some(Mention), None]),
        ("@sini siapa?", [Some(Mention), Some(Mention), None]),
        ("@gudang @Dewi tolong", [Some(Mention), Some(Mention), None]),
        ("retur dari Klaten", [None, Some(Mention), None]),
        ("returan saja", NOBODY),
    ];
    let mut scene = Scene::new();
    let team = scene
        .by(RANI)
        .act(|it| it.create_team("gudang", &[MemberId(RANI), MemberId(BUDI)]));
    assert!(team.is_ok());
    scene.by(DEWI).act(|it| it.add_keyword("Retur"));
    for (body, wanted) in lines {
        scene.begin();
        scene.say(BUDI, body);
        scene.check(body, wanted);
    }
    // Whoever said that they are away is not here.
    scene.by(DEWI).act(|it| it.set_my_presence(Presence::Away));
    if scene
        .by(DEWI)
        .root
        .offers(inupm_protocol::Capability::Presence)
    {
        scene.begin();
        scene.say(BUDI, "@here halo");
        scene.check("here", [Some(Mention), None, None]);
    }
    // Only for those who are in it.
    scene.begin();
    scene.by(RANI).say(MONEY, "@kanal @Budi gaji");
    scene.check("private", [None, Some(Mention), None]);
}

#[test]
fn replies() {
    let mut scene = Scene::new();
    let root = scene.say(RANI, "stok habis");
    scene.begin();
    let reply = |scene: &mut Scene, who: u64, body: &str, wanted: Hears| {
        scene.begin();
        let done = scene.by(who).act(|it| it.reply(chat(GENERAL), root, body));
        assert!(done.is_some());
        scene.check(body, wanted);
    };
    reply(&mut scene, DEWI, "satu", [Some(Reply), None, None]);
    reply(&mut scene, RANI, "dua", [None, Some(Reply), None]);
    let called = [Some(Reply), Some(Reply), None];
    reply(&mut scene, BUDI, "tiga", called);
    let all = [None, Some(Reply), Some(Mention)];
    reply(&mut scene, RANI, "@Budi empat", all);
    scene.by(DEWI).act(|it| it.add_keyword("lima"));
    reply(&mut scene, RANI, "lima", [None, Some(Mention), Some(Reply)]);
}

#[test]
fn comments() {
    let mut scene = Scene::new();
    // Rani made it, and it is Dewi's.
    let task = scene.task(RANI, DEWI);
    scene.begin();
    scene.comment(BUDI, task, None, "sudah?");
    let count = |scene: &Scene| [RANI, DEWI, BUDI].map(|it| scene.server.reasons(it).len());
    scene.meet();
    // The application knows who made a task from its history alone.
    assert_eq!(count(&scene), [1, 2, 0]);
    assert_eq!(scene.server.reasons(RANI)[0], (wire_comment(), BUDI));
    let first = scene.last_comment(task);

    scene.begin();
    scene.comment(DEWI, task, Some(first), "belum");
    scene.meet();
    let last = scene.server.reasons(BUDI);
    assert_eq!(last, [(inupm_protocol::InboxReason::Reply, DEWI)]);

    scene.begin();
    scene.comment(RANI, task, Some(first), "@Dewi @Budi tolong");
    scene.check("both", [None, Some(Mention), Some(Mention)]);

    // Someone who has no part in it, and one who only helps.
    let other = scene.task(DEWI, DEWI);
    scene.begin();
    scene.comment(DEWI, other, None, "catatan");
    scene.check("alone", NOBODY);
    scene
        .by(DEWI)
        .act(|it| it.set_helpers(other, &[MemberId(BUDI)]));
    scene.begin();
    scene.comment(DEWI, other, None, "lagi");
    scene.check("helper", [None, None, Some(Comment)]);
    scene.begin();
    scene.comment(DEWI, other, None, "@kanal lihat");
    scene.check("everyone", [Some(Mention), None, Some(Mention)]);
}

fn wire_comment() -> inupm_protocol::InboxReason {
    inupm_protocol::InboxReason::Comment
}

#[test]
fn reactions() {
    let mut scene = Scene::new();
    scene.say(RANI, "stok habis");
    scene.meet();
    let path = path(scene.by(RANI), GENERAL, "stok habis");
    let react = |scene: &mut Scene, who: u64, wanted: Hears| {
        scene.begin();
        scene
            .by(who)
            .act(|it| it.toggle_reaction(path, &ReactionKind::Agree));
        scene.check("a reaction", wanted);
    };
    react(&mut scene, RANI, NOBODY);
    react(&mut scene, DEWI, [Some(Reaction), None, None]);
    // The same item.
    react(&mut scene, BUDI, NOBODY);
    let from = |scene: &Scene| {
        let items = scene.server.reasons(RANI);
        items.iter().map(|it| it.1).collect::<Vec<_>>()
    };
    assert_eq!(from(&scene), [BUDI]);
    react(&mut scene, BUDI, NOBODY);
    assert_eq!(from(&scene), [DEWI]);
    react(&mut scene, DEWI, NOBODY);
    assert_eq!(from(&scene), [0; 0]);
    let part = scene.by(RANI).root.inbox_part(InboxList::All);
    assert_eq!(part.rows, 0, "all of them were taken back");
}

#[test]
fn owners_and_dates() {
    let mut scene = Scene::new();
    scene.begin();
    let task = scene.task(RANI, DEWI);
    scene.check("made for her", [None, Some(Assigned), None]);
    scene.begin();
    scene
        .by(RANI)
        .act(|it| it.set_task_owner(task, MemberId(BUDI)));
    scene.check("handed over", [None, None, Some(Assigned)]);
    scene.begin();
    scene
        .by(BUDI)
        .act(|it| it.set_task_owner(task, MemberId(BUDI)));
    scene
        .by(RANI)
        .act(|it| it.set_task_owner(task, MemberId(RANI)));
    scene.check("taken", NOBODY);

    let today = scene.by(RANI).root.now().day();
    scene.begin();
    scene
        .by(BUDI)
        .act(|it| it.set_task_due(task, Some(Due::on(today + 1))));
    scene.check("tomorrow", NOBODY);
    at(24 * 60);
    scene.server.tick();
    scene.check("due", [Some(InboxReason::Due), None, None]);
    // The one item of the date says something else from now on.
    at(2 * 24 * 60);
    scene.server.tick();
    scene.meet();
    let reasons: Vec<_> = scene.by(RANI).heard().into_iter().map(|it| it.0).collect();
    assert_eq!(reasons, [Overdue]);
    let day = Moment::new(today + 2, 8, 0);
    let item = scene.by(RANI).root.inbox_list(InboxList::Tasks)[0].lead;
    assert_eq!(item.at, day);
}

#[test]
fn a_server_that_was_off_for_days_says_everything_once() {
    let mut scene = Scene::new();
    let today = scene.by(RANI).root.now().day();
    for (title, days) in [("satu", 1), ("dua", 2), ("tiga", 5)] {
        let task = scene.by(RANI).plan(title);
        scene
            .by(RANI)
            .act(|it| it.set_task_due(task, Some(Due::on(today + days))));
    }
    scene.begin();
    at(5 * 24 * 60);
    scene.server.tick();
    scene.server.tick();
    scene.meet();
    let mut reasons: Vec<_> = scene.by(RANI).heard().into_iter().map(|it| it.0).collect();
    reasons.sort_by_key(|it| format!("{it:?}"));
    assert_eq!(reasons, [InboxReason::Due, Overdue, Overdue]);
    let (_, news) = scene.by(RANI).told();
    assert!(news.len() <= 3);
}

#[test]
fn an_edit_calls_whom_it_names_anew() {
    let mut scene = Scene::new();
    scene.say(BUDI, "@Rani tolong");
    scene.begin();
    let edited = path(scene.by(BUDI), GENERAL, "@Rani tolong");
    scene
        .by(BUDI)
        .act(|it| it.edit_message(edited, "@Rani @Dewi tolong"));
    scene.check("named", [None, Some(Mention), None]);
    scene.begin();
    scene.by(BUDI).act(|it| it.edit_message(edited, "sudah"));
    scene.meet();
    assert_eq!(scene.server.reasons(RANI).len(), 1, "it was said");
}
