//! Four devices of three people do whatever a die says, in histories that are
//! longer than what they hold.

use std::collections::BTreeMap;

use super::{super::asked, device::Device, oracle, server::Server};
use crate::{
    ApprovalDraft, ApprovalKind, ChannelDraft, ChatChange, Conversation, ConversationId,
    DeletedMessage, Destination, Emoji, MeetingId, MeetingPlan, MemberId, MessageId, MessagePath,
    OnScreen, ReactionKind, SetupChange, Workspace, sync::tests::walk::Dice,
};

const PEOPLE: [(u64, &str); 3] = [(1, "Rani"), (2, "Dewi"), (3, "Budi")];

/// What a person can still take back.
#[derive(Default)]
struct Notices {
    messages: Vec<DeletedMessage>,
    chats: Vec<ChatChange>,
    meetings: Vec<(MeetingId, Option<MeetingPlan>)>,
    approvals: Vec<SetupChange>,
}

struct Walk {
    dice: Dice,
    texts: u32,
    planned: usize,
    asked: usize,
    answered: usize,
    /// Whatever was said, and on which device.
    said: BTreeMap<String, usize>,
}

/// Everything on a screen, with where it is.
fn paths(chat: &Conversation) -> Vec<MessagePath> {
    let mut paths = Vec::new();
    for message in chat.messages.iter().chain(&chat.apart) {
        let path = message.said_in.filter(|said| said.id == message.id);
        paths.push(path.unwrap_or(MessagePath::in_chat(chat.id, message.id)));
        paths.extend(message.replies.iter().map(|reply| MessagePath {
            chat: chat.id,
            parent: Some(message.id),
            id: reply.id,
        }));
    }
    paths
}

impl Walk {
    fn new(seed: u64) -> Self {
        Self {
            dice: Dice(seed),
            texts: 0,
            planned: 0,
            asked: 0,
            answered: 0,
            said: BTreeMap::new(),
        }
    }

    fn text(&mut self) -> String {
        self.texts += 1;
        let calls = self.dice.pick(&["", "", "", " @Rani", " @Dewi", " @kanal"]);
        format!("kata {}{}", self.texts, calls.expect("one"))
    }

    fn note(&mut self, text: &str, by: usize) {
        self.said.insert(text.to_owned(), by);
    }

    fn chat(&mut self, data: &Workspace) -> Option<ConversationId> {
        let ids: Vec<_> = data.conversations.iter().map(|it| it.id).collect();
        self.dice.pick(&ids)
    }

    fn message(&mut self, data: &Workspace, is_mine: bool) -> Option<MessagePath> {
        let chat = data.conversation(self.chat(data)?)?;
        let mut paths = paths(chat);
        paths.retain(|path| {
            let message = data.message_at(*path).expect("it is there");
            !is_mine || message.author == data.me()
        });
        self.dice.pick(&paths)
    }

    fn root(&mut self, data: &Workspace) -> Option<(ConversationId, MessageId)> {
        let path = self.message(data, false)?;
        let is_said = data.message_at(path)?.event.is_none();
        is_said.then_some((path.chat, path.parent.unwrap_or(path.id)))
    }

    fn act(&mut self, data: &mut Workspace, notices: &mut Notices, by: usize) {
        match self.dice.roll(30) {
            0..=4 => {
                if let Some(chat) = self.chat(data) {
                    let text = self.text();
                    if data.post(chat, &text).is_some() {
                        self.note(&text, by);
                    }
                }
            }
            5..=8 => {
                if let Some((chat, root)) = self.root(data) {
                    let text = self.text();
                    let is_echoed = self.dice.roll(3) == 0;
                    let sent = data.reply_with(chat, root, &text, Vec::new(), is_echoed);
                    if sent.is_some() {
                        self.note(&text, by);
                    }
                }
            }
            9 => {
                if let Some(path) = self.message(data, true) {
                    let known = data.message_at(path).map(|it| it.body.to_string());
                    let text = self.text();
                    if data.edit_message(path, &text)
                        && let Some(by) = known.and_then(|it| self.said.remove(&it))
                    {
                        // Whatever became of the first text, one of them stays.
                        self.said.insert(text, by + 100);
                    }
                }
            }
            10 | 11 => {
                if let Some(path) = self.message(data, true) {
                    notices.messages.extend(data.delete_message(path));
                }
            }
            12 => {
                if let Some(deleted) = notices.messages.pop() {
                    data.restore_message(&deleted);
                }
            }
            13 | 14 => {
                let party = ReactionKind::Emoji(Emoji::Plain("🎉".into()));
                let kinds = [ReactionKind::Agree, ReactionKind::Love, party];
                let kind = self.dice.pick(&kinds).expect("one");
                if let Some(path) = self.message(data, false) {
                    data.toggle_reaction(path, &kind);
                }
            }
            15 => {
                if let Some(path) = self.message(data, false) {
                    match data.pin_of(path) {
                        Some(_) => _ = data.unpin(path),
                        None => _ = data.pin(path),
                    }
                }
            }
            16 => {
                if let Some(path) = self.message(data, false) {
                    if data.is_saved(path) {
                        data.unsave(path);
                    } else {
                        data.save(path);
                    }
                }
            }
            17 => {
                if let Some((chat, root)) = self.root(data) {
                    let is_followed = self.dice.roll(2) == 0;
                    data.set_followed(chat, root, is_followed);
                }
            }
            18 => {
                if let Some((chat, root)) = self.root(data) {
                    data.see_replies(chat, root);
                }
            }
            19 | 20 => {
                if let Some(chat) = self.chat(data) {
                    data.mark_read(chat);
                }
            }
            21 => {
                if let Some(path) = self.message(data, false) {
                    data.mark_unread_from(path.chat, path.id);
                }
            }
            22 => self.pass_on(data),
            23 | 24 => self.meet(data, notices),
            _ => self.people(data, notices),
        }
    }

    fn pass_on(&mut self, data: &mut Workspace) {
        let path = self.message(data, false);
        let to = self.chat(data);
        if let Some((path, to)) = path.zip(to)
            && let Some(quote) = data.quote_of(path)
        {
            data.forward(quote, Destination::Conversation(to), "");
        }
    }

    fn meet(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let known: Vec<_> = data.meetings.iter().map(|it| it.id).collect();
        let (id, chat) = (self.dice.pick(&known), self.chat(data));
        let ahead = [60, 90, 600][self.dice.roll(3)];
        self.texts += 1;
        let plan = MeetingPlan {
            title: format!("Rapat {}", self.texts).into(),
            at: data.now().plus_minutes(ahead),
            minutes: 30,
            people: vec![MemberId(2), MemberId(3)],
            room: None,
            note: "".into(),
        };
        match (self.dice.roll(6), id, chat) {
            (0 | 1, _, Some(chat)) => {
                // Not everyone may write everywhere.
                let new = data.plan_meeting(chat, plan).ok();
                self.planned += usize::from(new.is_some());
            }
            (2, Some(id), _) => {
                let old = data.edit_meeting(id, plan).ok();
                notices.meetings.extend(old.map(|old| (id, Some(old))));
            }
            (3, Some(id), _) if data.cancel_meeting(id) => notices.meetings.push((id, None)),
            _ => {
                match notices.meetings.pop() {
                    Some((id, Some(plan))) => data.restore_plan(id, plan),
                    Some((id, None)) => data.restore_meeting(id),
                    None => false,
                };
            }
        }
    }

    fn approve(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let ids = |some: Vec<&crate::Approval>| some.iter().map(|it| it.id).collect::<Vec<_>>();
        let mine = self.dice.pick(&ids(data.my_approvals()));
        let asked = self.dice.pick(&ids(data.approvals_for_me()));
        match (self.dice.roll(8), mine, asked) {
            (0 | 1, ..) => {
                self.texts += 1;
                let others = [MemberId(1), MemberId(2), MemberId(3)];
                let others = others.into_iter().filter(|it| *it != data.me());
                let mut approvers: Vec<_> = others.collect();
                if self.dice.roll(2) == 0 {
                    approvers.reverse();
                }
                approvers.truncate(self.dice.roll(2) + 1);
                let root = self.root(data).filter(|_| self.dice.roll(2) == 0);
                let chat = root.map(|(chat, root)| (chat, Some(root)));
                let draft = ApprovalDraft {
                    kind: ApprovalKind::Other,
                    title: format!("Rahasia-{}-", self.texts),
                    note: String::new(),
                    files: Vec::new(),
                    approvers,
                    is_in_order: self.dice.roll(2) == 0,
                    task: None,
                    chat: chat.or(self.chat(data).map(|chat| (chat, None))),
                };
                let (_, change) = data.ask_approval(draft).expect("complete");
                notices.approvals.extend(change);
                self.asked += 1;
            }
            (2..=4, _, Some(id)) => {
                let reason = self.text();
                let is_yes = self.dice.roll(3) > 0;
                notices
                    .approvals
                    .extend(data.answer_approval(id, is_yes, &reason));
                self.answered += 1;
            }
            (5, Some(id), _) => notices.approvals.extend(data.withdraw_approval(id)),
            (6, ..) => {
                if let Some(change) = notices.approvals.pop() {
                    data.undo_setup(change);
                }
            }
            _ => {}
        }
    }

    fn people(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let who = MemberId(self.dice.pick(&[1, 2, 3]).expect("one"));
        match self.dice.roll(9) {
            0 => {
                let others = [MemberId(1), MemberId(2), MemberId(3)];
                let people = if self.dice.roll(2) == 0 {
                    vec![who]
                } else {
                    others.to_vec()
                };
                data.start_chat(&people);
            }
            1 => {
                let name = self.dice.pick(&["gudang", "kirim", "kasir"]).expect("one");
                let draft = ChannelDraft {
                    name: name.into(),
                    is_private: self.dice.roll(3) == 0,
                    members: vec![who],
                    ..ChannelDraft::default()
                };
                // The die may choose a name that is taken.
                _ = data.create_channel(&draft);
            }
            2 => {
                let Some(chat) = self.chat(data) else { return };
                if let Some(mut settings) = data.channel_settings(chat) {
                    match self.dice.roll(3) {
                        0 => settings.name = format!("kanal-{}", self.dice.roll(4)),
                        1 => settings.is_private = !settings.is_private,
                        _ => settings.purpose = format!("guna {}", self.dice.roll(9)),
                    }
                    if let Ok(change) = data.edit_channel(chat, &settings) {
                        notices.chats.extend(change);
                    }
                }
            }
            3 => {
                if let Some(chat) = self.chat(data) {
                    notices.chats.extend(data.join_channel(chat));
                }
            }
            4 => {
                if let Some(chat) = self.chat(data) {
                    notices.chats.extend(data.leave_chat(chat));
                }
            }
            5 => {
                if let Some(chat) = self.chat(data) {
                    notices.chats.extend(data.add_people(chat, &[who]));
                }
            }
            6 => {
                if let Some(chat) = self.chat(data) {
                    notices.chats.extend(data.remove_person(chat, who));
                }
            }
            7 => {
                if let Some(chat) = self.chat(data) {
                    let is_manager = self.dice.roll(2) == 0;
                    notices
                        .chats
                        .extend(data.set_manager(chat, who, is_manager));
                }
            }
            _ => {
                if let Some(change) = notices.chats.pop() {
                    data.undo_chat_change(&change);
                }
            }
        }
    }

    /// Somebody opens something, scrolls, or goes to a message.
    fn browse(&mut self, device: &mut Device, server: &Server) {
        let data = &device.root;
        match self.dice.roll(10) {
            0..=2 => {
                let mut looks = Vec::new();
                if let Some(chat) = self.chat(data) {
                    looks.push(OnScreen::Chat(chat));
                }
                if self.dice.roll(2) == 0
                    && let Some((chat, root)) = self.root(data)
                {
                    looks = vec![OnScreen::Thread(chat, root)];
                }
                match self.dice.roll(6) {
                    0 => looks = vec![OnScreen::Threads],
                    1 => looks.push(OnScreen::Saved),
                    2 => {
                        if let Some(chat) = self.chat(data) {
                            looks.push(OnScreen::Pins(chat));
                        }
                    }
                    _ => {}
                }
                device.look(looks);
            }
            3 | 4 => {
                let row = self.row(data);
                let is_up = self.dice.roll(3) > 0;
                if let Some(row) = row {
                    device.act(|it| {
                        if is_up {
                            it.load_earlier(row)
                        } else {
                            it.load_later(row)
                        }
                    });
                }
            }
            5..=7 => {
                // Such as a result of a search, which may be out of sight.
                let is_reply = self.dice.roll(2) == 0;
                let all = server.now().messages.values();
                let all: Vec<_> = all.filter(|it| it.it.reply.is_some() == is_reply).collect();
                let Some(found) = self.dice.pick(&all) else {
                    return;
                };
                let path = MessagePath {
                    chat: found.it.conversation.into(),
                    parent: found.it.reply.map(|it| it.thread.into()),
                    id: found.it.id.into(),
                };
                let look = match path.parent {
                    Some(root) => OnScreen::Thread(path.chat, root),
                    None => OnScreen::Chat(path.chat),
                };
                device.look(vec![look]);
                device.act(|it| it.go_to(path));
                if device.is_connected() && self.dice.roll(2) == 0 {
                    device.ask();
                    device.stream(server);
                    while device.receive() {}
                }
            }
            8 => {
                if let Some(row) = self.row(data) {
                    device.act(|it| it.go_to_newest(row));
                }
            }
            _ => _ = device.act(Workspace::load_threads),
        }
    }

    fn row(&mut self, data: &Workspace) -> Option<(ConversationId, Option<MessageId>)> {
        let looks = self.dice.pick(&data.windows.looks)?;
        match looks {
            OnScreen::Thread(id, root) if self.dice.roll(3) > 0 => Some((id, Some(root))),
            OnScreen::Chat(id) | OnScreen::Thread(id, _) => Some((id, None)),
            _ => None,
        }
    }
}

/// How often something happened that the walks are there for.
#[derive(Clone, Copy, Debug, Default)]
struct Happened {
    islands: usize,
    loads: usize,
    refusals: usize,
    moves: usize,
    missed: usize,
    meetings: usize,
    asked: usize,
    answered: usize,
    islands_of_threads: usize,
}

impl Happened {
    fn look(&mut self, device: &Device) {
        for chat in device.replica.base.chats.values() {
            self.islands += usize::from(chat.timeline.island.is_some());
            let threads = chat.threads.values();
            self.islands_of_threads += threads.filter(|it| it.island.is_some()).count();
        }
    }

    fn count(&mut self, devices: &[Device]) {
        for device in devices {
            self.loads += device.loads;
            self.refusals += device.refused.len();
            self.moves += device.moved.len();
            self.missed += device.missed.len();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Short,
    /// So long that a timeline gives back what nobody looks at.
    Long,
    WithBackups,
}

fn check_plans(chat: ConversationId, fresh: &Workspace, known: &Workspace) {
    let plans = |data: &Workspace| {
        let ahead = data.meetings_ahead(chat).into_iter();
        let ahead = ahead.map(|it| (it.id, it.by, it.plan.clone()));
        ahead.collect::<Vec<_>>()
    };
    assert_eq!(plans(fresh), plans(known));
}

/// Everyone comes into a history that is much longer than a page.
fn begin(server: &mut Server, kind: Kind) {
    let mut founder = Device::new(1, 1, server);
    founder.act(|data| {
        for name in ["umum", "toko"] {
            let draft = ChannelDraft {
                name: name.into(),
                members: vec![MemberId(2), MemberId(3)],
                ..ChannelDraft::default()
            };
            let chat = data.create_channel(&draft).expect("a free name");
            // Few of those that are asked later reach anybody.
            let asked = data.ask_approval(ApprovalDraft {
                kind: ApprovalKind::Other,
                title: format!("Rahasia-{name}-"),
                note: String::new(),
                files: Vec::new(),
                approvers: vec![MemberId(2), MemberId(3)],
                is_in_order: name == "umum",
                task: None,
                chat: Some((chat, None)),
            });
            assert!(asked.is_ok());
            let count = if kind == Kind::Long { 560 } else { 60 };
            for n in 0..count {
                let message = data.post(chat, &format!("lama {n}")).expect("a message");
                let replies = if n % 20 == 5 { 14 } else { 0 };
                for reply in 0..replies {
                    let text = format!("jawaban {n} {reply}");
                    data.reply_with(chat, message, &text, Vec::new(), reply % 7 == 3);
                }
            }
        }
    });
    founder.settle(server);
}

fn walk(seed: u64, kind: Kind, happened: &mut Happened) {
    let mut walk = Walk::new(seed);
    let pages: &[usize] = if kind == Kind::Long {
        &[50]
    } else {
        &[4, 6, 10]
    };
    let page = walk.dice.pick(pages).expect("one");
    let mut server = Server::new(&PEOPLE, page);
    begin(&mut server, kind);
    // Dewi has two of them.
    let mut devices: Vec<_> = [(1, 5), (2, 2), (3, 3), (2, 4)]
        .into_iter()
        .map(|(who, seed)| Device::new(who, seed, &server))
        .collect();
    let mut notices: Vec<_> = devices.iter().map(|_| Notices::default()).collect();
    for _ in 0..500 {
        let ix = walk.dice.roll(devices.len());
        let device = &mut devices[ix];
        match walk.dice.roll(30) {
            0..=8 => {
                let notices = &mut notices[ix];
                device.act(|data| walk.act(data, notices, ix));
            }
            9..=13 => walk.browse(device, &server),
            14 => device.save_copy(),
            15 => device.save_workspace(),
            16 => {
                if walk.dice.roll(3) == 0 {
                    device.save();
                    notices[ix] = Notices::default();
                    device.restart();
                } else {
                    device.save_copy();
                    device.send();
                }
            }
            17 => {
                if walk.dice.roll(4) == 0 {
                    device.cut();
                }
            }
            18 => {
                if !device.is_connected() {
                    device.connect(&server);
                }
            }
            19 | 20 => _ = device.send(),
            21 | 22 => device.reach(&mut server),
            23 => device.hear(),
            24 => _ = device.ask(),
            25 => device.stream(&server),
            26 if kind == Kind::WithBackups && walk.dice.roll(40) == 0 => {
                let count = walk.dice.roll(12);
                server.go_back(count);
                devices.iter_mut().for_each(Device::cut);
            }
            26 if walk.dice.roll(10) == 0 => device.settle(&mut server),
            27 if walk.dice.roll(10) == 0 && device.replica.waiting() == 0 => {
                // The folder of the application is gone.
                *device = device.anew(&server);
                notices[ix] = Notices::default();
            }
            28 => {
                let notices = &mut notices[ix];
                device.act(|data| walk.approve(data, notices));
            }
            _ => _ = device.receive(),
        }
        oracle::check(&devices[ix], &server);
        oracle::check_screen(&devices[ix], &server);
        happened.look(&devices[ix]);
    }
    for _ in 0..2 {
        for device in &mut devices {
            device.settle(&mut server);
            oracle::check(device, &server);
            oracle::check_screen(device, &server);
            if kind != Kind::WithBackups {
                oracle::check_secrets(device, &server);
            }
        }
    }
    happened.count(&devices);
    happened.meetings += walk.planned;
    happened.asked += walk.asked;
    happened.answered += walk.answered;
    if kind != Kind::WithBackups {
        walk.count_words(&devices, &server);
    }
    ends_the_same(&mut devices, &mut server);
}

impl Walk {
    /// Every text is on the server once, or its author still has it.
    fn count_words(&self, devices: &[Device], server: &Server) {
        let kept = server.now().messages.values();
        let on_server: Vec<_> = kept
            .filter_map(|kept| match &kept.it.content {
                inupm_protocol::MessageContent::Text { body, .. } if !body.is_empty() => {
                    Some(body.as_str())
                }
                _ => None,
            })
            .collect();
        for (text, by) in &self.said {
            let count = on_server.iter().filter(|it| *it == text).count();
            let is_unsent = devices.iter().any(|device| {
                let mut unsent = device.replica.unsent().iter();
                unsent.any(|it| it.text == *text)
            });
            if *by < 100 {
                assert_eq!(count == 1, !is_unsent, "{text} of {by}: {count}");
            }
            assert!(count <= 1, "{text} twice");
        }
    }
}

/// Whoever reads everything sees the same as someone who comes for the first
/// time.
fn ends_the_same(devices: &mut [Device], server: &mut Server) {
    for (device, seed) in devices.iter_mut().zip(90..) {
        let mut fresh = Device::new(device.me.get(), seed, server);
        fresh.read_everything(server);
        device.read_everything(server);
        assert_eq!(asked::picture(&fresh.root), asked::picture(&device.root));
        for chat in &fresh.root.conversations {
            let known = device.chat(chat.id);
            check_plans(chat.id, &fresh.root, &device.root);
            let about = |chat: &Conversation| {
                let people = (chat.members.clone(), chat.managers.clone());
                let unread = (
                    chat.unread,
                    chat.first_unread.filter(|_| !chat.mine.is_kept_unread),
                );
                (
                    chat.name.clone(),
                    chat.kind,
                    chat.is_private,
                    people,
                    unread,
                )
            };
            if !known.mine.is_kept_unread {
                assert_eq!(about(chat), about(known));
            }
            // How much is here of a thread depends on what someone opened.
            let picture = |chat: &Conversation| {
                let messages = chat.messages.iter().map(|it| {
                    let mut it = it.clone();
                    it.replies.clear();
                    if let Some(thread) = &mut it.thread {
                        thread.window = crate::Window::WHOLE;
                    }
                    format!("{it:?}")
                });
                messages.collect::<Vec<_>>()
            };
            assert_eq!(picture(chat), picture(known));
        }
    }
}

fn walks(seeds: std::ops::Range<u64>, kind: Kind) -> Happened {
    let mut all = Happened::default();
    for seed in seeds {
        println!("seed {seed}");
        walk(seed, kind, &mut all);
    }
    println!("{all:?}");
    all
}

/// `INUPM_WALKS` asks for more of them than every run needs.
fn many(few: u64) -> u64 {
    let wanted = std::env::var("INUPM_WALKS").ok();
    let wanted = wanted.and_then(|it| it.parse::<u64>().ok());
    few * wanted.unwrap_or(1)
}

#[test]
fn whatever_part_is_held_is_exactly_what_the_server_has() {
    let happened = walks(8..8 + many(4), Kind::Short);
    assert!(happened.islands > 0 && happened.islands_of_threads > 0);
    assert!(happened.loads > 0 && happened.refusals > 0 && happened.meetings > 0);
    assert!(happened.asked > 0 && happened.answered > 0);
}

#[test]
#[ignore = "takes long"]
fn also_in_a_long_history() {
    walks(500..500 + many(1), Kind::Long);
}

#[test]
fn also_after_a_backup() {
    walks(1000..1000 + many(2), Kind::WithBackups);
}
