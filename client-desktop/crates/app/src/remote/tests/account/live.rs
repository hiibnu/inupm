//! What goes both ways over the open connection: parts of a long history, who
//! writes, and who is there.

use inupm_domain::{MessageId, MessagePath, Presence, TalkPlace};

use super::{
    super::server::{OLD, PAGE},
    *,
};

const RANI_HERE: u64 = 1;
const DEWI_HERE: MemberId = MemberId(2);
const COUNT: u64 = 400;

fn old(position: u64) -> MessageId {
    MessageId(OLD + position)
}

/// Rani in a workspace with a long history, with a connection.
async fn sit_down<'a>(cx: &'a mut TestAppContext, folder: &Folder, server: &FakeServer) -> Run<'a> {
    {
        let mut world = server.world();
        world.is_talking = true;
        world.online = vec![RANI_HERE, DEWI_HERE.0];
        offices(&mut world);
        world.talk(RAKIT, COUNT);
    }
    let mut run = Run::open(cx, folder, server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.until("somebody is there", |run| {
        run.data(|data| data.presence_of(DEWI_HERE).is_some())
    });
    run
}

impl Run<'_> {
    /// The positions of the messages in the timeline.
    fn here(&mut self) -> Vec<u64> {
        self.data(|data| {
            let chat = data.conversation(GENERAL).expect("the channel");
            chat.messages.iter().map(|it| it.id.0 - OLD).collect()
        })
    }

    fn go_to(&mut self, position: u64) {
        let shell = self.shell.clone();
        self.act(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.go_to_path(MessagePath::in_chat(GENERAL, old(position)), window, cx);
            });
        });
    }

    fn is_loading(&mut self) -> bool {
        self.data(|data| {
            let chat = data.conversation(GENERAL).expect("the channel");
            chat.messages_here().is_loading
        })
    }
}

/// Everything that is kept of the server.
fn copies(folder: &Folder) -> Vec<(PathBuf, Vec<u8>)> {
    let files = fs::read_dir(folder.0.join("sync")).expect("a folder");
    let files = files.map(|it| it.expect("a file").path());
    let mut files: Vec<_> = files
        .map(|path| (path.clone(), fs::read(path).expect("a file")))
        .collect();
    files.sort();
    files
}

fn is_row(rows: &[u64]) -> bool {
    rows.windows(2).all(|it| it[0] + 1 == it[1])
}

#[gpui_kit::test]
async fn a_long_history_comes_in_parts(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("parts"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    // The end is there, and nobody asks for more before someone wants it.
    assert_eq!(run.here().first(), Some(&(COUNT - PAGE + 1)));
    run.linger();
    assert_eq!(server.world().loads.len(), 0);

    // An old message comes with those around it, and stands on the screen.
    run.go_to(120);
    run.until("the message is there", |run| {
        run.is_shown(("message", OLD + 120))
    });
    let here = run.here();
    assert!(is_row(&here) && here.contains(&120) && !here.contains(&COUNT));
    assert!(run.is_shown("to-newest"), "there is a way back");
    run.linger();
    assert!(!run.is_loading());

    // Whatever others write meanwhile does not move the reader.
    run.click("to-newest");
    run.until("the end is there", |run| {
        run.is_shown(("message", OLD + COUNT))
    });
    assert!(!run.is_shown("to-newest"));

    // The way back is asked for page by page, without a gap.
    let mut before = run.here()[0];
    for _ in 0..3 {
        run.workspace.update(run.cx, |data, cx| {
            assert!(data.load_earlier((GENERAL, None)));
            cx.notify();
        });
        run.until("more of it", |run| run.here()[0] < before);
        let here = run.here();
        assert!(is_row(&here) && here.last() == Some(&COUNT));
        assert_eq!(here[0], before - PAGE);
        before = here[0];
    }
}

#[gpui_kit::test]
async fn a_message_that_is_gone_is_told_and_not_waited_for(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("gone"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    let before = run.act(|window, cx| window.notifications(cx).len());
    run.go_to(COUNT + 9);
    run.until("it is told", |run| {
        run.act(|window, cx| window.notifications(cx).len()) == before + 1
    });
    let asked = server.world().loads.len();
    run.linger();
    assert_eq!(server.world().loads.len(), asked, "and not asked for again");
    assert!(run.is_shown(("message", OLD + COUNT)));
}

/// What someone wants to see without a connection comes with the next one.
#[gpui_kit::test]
async fn what_was_asked_for_offline_comes_later(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("asked"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    server.set_down(true);
    run.until("it is offline", |run| {
        run.data(|data| data.connection() == Connection::Offline)
    });
    run.go_to(120);
    run.linger();
    assert!(!run.here().contains(&120));
    server.set_down(false);
    run.live();
    run.until("the message is there", |run| {
        run.is_shown(("message", OLD + 120))
    });
}

#[gpui_kit::test]
async fn keys_tell_that_someone_writes_and_nothing_else_does(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("writes"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    let shell = run.shell.clone();
    run.act(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.active_chat().clone().update(cx, |chat, cx| {
                chat.focus(window, cx);
            });
        });
    });
    run.linger();
    assert_eq!(server.world().typed.len(), 0, "a look is no key");
    for word in ["Halo", " Dewi", ", apa", " kabar"] {
        run.act(|window, cx| window.input(word, cx));
    }
    run.until("it is told", |_| !server.world().typed.is_empty());
    run.linger();
    // Once for all of it, because the last one still counts.
    let typed = server.world().typed.clone();
    assert_eq!(typed, [json!({ "conversation": GENERAL.0 })]);
}

#[gpui_kit::test]
async fn who_writes_and_who_is_there_end_by_themselves(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("ends"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    let before = copies(&folder);
    assert_eq!(before.len(), 1, "a copy of the workspace");
    let place = TalkPlace::Chat(GENERAL);
    let typing = json!({ "frame": "typing", "lane": { "conversation": GENERAL.0 },
        "member": DEWI_HERE.0 });
    server.world().whisper(&typing);
    run.until("she writes", |run| run.is_shown("typing"));
    assert_eq!(run.data(|data| data.typing_in(place)), Some(DEWI_HERE));
    // Nobody tells that she stopped.
    let begin = Instant::now();
    run.until_later("it is over", |run| !run.is_shown("typing"));
    assert!(begin.elapsed() > Duration::from_secs(4));

    let left = json!({ "frame": "presence", "left": [DEWI_HERE.0] });
    server.world().whisper(&left);
    run.until("she is gone", |run| {
        run.data(|data| data.presence_of(DEWI_HERE)) == Some(Presence::Offline)
    });
    let came = json!({ "frame": "presence", "came": [DEWI_HERE.0] });
    server.world().whisper(&came);
    server.world().whisper(&typing);
    run.until("she is back", |run| run.is_shown("typing"));

    // Without a connection nobody knows anything of it.
    server.set_down(true);
    run.until("it is offline", |run| {
        run.data(|data| data.connection() == Connection::Offline)
    });
    assert_eq!(run.data(|data| data.presence_of(DEWI_HERE)), None);
    assert_eq!(run.data(|data| data.typing_in(place)), None);
    assert_eq!(copies(&folder), before, "and no file ever knew");
}

/// Whoever makes a workspace is alone at first, with the field open already.
#[gpui_kit::test]
async fn whoever_comes_later_can_be_mentioned(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("mention"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, TOKO);
    run.live();
    assert!(run.is_shown("composer") && !run.is_shown("mention"));
    server.world().add_member(TOKO, DEWI, "Dewantari", "member");
    run.until("the button is there", |run| run.is_shown("mention"));
    run.act(|window, cx| window.click("mention", cx));
    run.settle();
    assert!(run.is_shown("suggestions"));
}
