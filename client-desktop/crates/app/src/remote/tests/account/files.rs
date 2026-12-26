//! Files on their way to the server and back, over lines that break and starts
//! that end in the middle.

use std::path::Path;

use inupm_domain::{Delivery, DraftPlace, FileSource, MessageId, NewFile, Picture, UploadProblem};

use super::*;
use crate::custom_emoji::EmojiManager;

const PLACE: DraftPlace = DraftPlace::Chat(GENERAL);
const MB: usize = 1024 * 1024;
/// One point, as others write it.
const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\
    \0\0\0\rIDATx\xdacd\xf8\xcfP\x0f\0\x03\x86\x01\x80Z4}k\0\0\0\0IEND\xaeB`\x82";

/// Three parts, and none of them the same.
fn report(folder: &Folder, first: u8) -> PathBuf {
    fs::create_dir_all(&folder.0).expect("a folder");
    let path = folder.0.join("laporan.bin");
    let bytes = (0..20 * MB).map(|it| u8::try_from(it / MB).expect("small") ^ first);
    fs::write(&path, bytes.collect::<Vec<_>>()).expect("written");
    path
}

async fn sit_down<'a>(cx: &'a mut TestAppContext, folder: &Folder, server: &FakeServer) -> Run<'a> {
    {
        let mut world = server.world();
        (world.is_talking, world.has_files) = (true, true);
        offices(&mut world);
    }
    let mut run = Run::open(cx, folder, server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run
}

impl Run<'_> {
    fn send_file(&mut self, words: &str, path: &Path) -> MessageId {
        let file = NewFile {
            name: "laporan.bin".into(),
            size: fs::metadata(path).expect("a file").len(),
            source: FileSource::Path(path.into()),
        };
        let sent = self.workspace.update(self.cx, |data, cx| {
            assert_eq!(data.attach(PLACE, vec![file]), 1);
            let files = data.take_draft(PLACE);
            cx.notify();
            data.post_with(GENERAL, words, files).expect("a message")
        });
        self.cx.run_until_parked();
        sent
    }

    fn problem(&mut self, id: MessageId) -> Option<UploadProblem> {
        self.data(|data| {
            let message = data.message(GENERAL, id)?;
            Some(data.uploading(message)?.problem.as_ref()?.1)
        })
    }
}

impl Folder {
    /// What a killed application leaves: nothing had time to write any more.
    fn as_it_is(&self, name: &str) -> Self {
        fn copy(from: &Path, to: &Path) {
            fs::create_dir_all(to).expect("a folder");
            for entry in fs::read_dir(from).expect("a folder").flatten() {
                let (from, to) = (entry.path(), to.join(entry.file_name()));
                if from.is_dir() {
                    copy(&from, &to);
                } else if fs::read(&from).is_ok_and(|bytes| fs::write(&to, bytes).is_err()) {
                    panic!("a file is not copied");
                }
            }
        }
        let new = Self::new(name);
        copy(&self.0, &new.0);
        new
    }

    /// The pictures that are kept.
    fn cached(&self) -> Vec<PathBuf> {
        let accounts = fs::read_dir(self.0.join("cache"));
        let accounts = accounts.into_iter().flatten().flatten();
        let files = accounts.filter_map(|it| fs::read_dir(it.path()).ok());
        files.flatten().flatten().map(|it| it.path()).collect()
    }
}

#[gpui_kit::test]
async fn a_line_that_breaks_costs_only_the_part_on_it(cx: &mut TestAppContext) {
    let (folder, away) = (Folder::new("breaks"), Folder::new("breaks-files"));
    let server = FakeServer::start();
    let mut run = sit_down(cx, &folder, &server).await;
    let path = report(&away, 0);
    server.world().storage.cut_puts = 1;
    let id = run.send_file("satu", &path);
    run.post("dua");
    run.until("it shows how far it is", |run| {
        run.is_shown(("cancel-upload", id.0))
    });
    run.until_later("both arrive", |_| server.world().said(RAKIT).len() == 2);
    let world = server.world();
    assert_eq!(world.said(RAKIT), ["satu", "dua"]);
    let (file, stored) = world.storage.files.iter().next().expect("one file");
    let puts: Vec<_> = (0..3).map(|part| (*file, part)).collect();
    assert_eq!(world.storage.puts, puts);
    assert!(stored.is_used && stored.bytes() == fs::read(&path).expect("a file"));
    assert_eq!(world.storage.dropped, [] as [u64; 0]);
    drop(world);
    run.linger();
    assert!(!run.is_shown(("cancel-upload", id.0)));
}

#[gpui_kit::test]
async fn a_killed_application_goes_on_where_the_server_is(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let (folder, away) = (Folder::new("killed"), Folder::new("killed-files"));
    let server = FakeServer::start();
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().storage.cut_from = Some(1);
    run.send_file("satu", &report(&away, 0));
    run.post("dua");
    run.until("a part arrives", |_| server.world().storage.puts.len() == 1);
    let left = folder.as_it_is("killed-later");
    server.set_down(true);
    // Its threads would outlive it only here, where the process goes on.
    run.remote(|remote, _| {
        remote.session = None;
        remote.uploads = remote::uploads::Uploads::default();
    });
    run.cx.quit();

    server.world().storage.cut_from = None;
    server.set_down(false);
    let mut run = Run::open(later, &left, &server).await;
    run.live();
    run.until_later("both arrive", |_| server.world().said(RAKIT).len() == 2);
    run.linger();
    let world = server.world();
    assert_eq!(world.said(RAKIT), ["satu", "dua"], "once and in order");
    let parts: Vec<_> = world.storage.puts.iter().map(|it| it.1).collect();
    assert_eq!(parts, [0, 1, 2], "nothing goes twice");
    assert_eq!(world.storage.files.len(), 1);
}

#[gpui_kit::test]
async fn a_file_that_changed_goes_only_if_someone_wants_it(cx: &mut TestAppContext) {
    let (folder, away) = (Folder::new("changed"), Folder::new("changed-files"));
    let server = FakeServer::start();
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().storage.cut_from = Some(1);
    let id = run.send_file("satu", &report(&away, 0));
    run.until("a part arrives", |_| server.world().storage.puts.len() == 1);
    // The new one has the same size.
    thread::sleep(Duration::from_millis(20));
    let path = report(&away, 0x80);
    server.world().storage.cut_from = None;
    run.until_later("it is told", |run| {
        run.problem(id) == Some(UploadProblem::Changed)
    });
    assert_eq!(server.world().said(RAKIT), [] as [String; 0]);
    run.click(("upload-as-it-is", id.0));
    run.until_later("it arrives", |_| server.world().said(RAKIT).len() == 1);
    let world = server.world();
    assert_eq!(world.storage.dropped.len(), 1, "the old one is let go");
    let stored = world.storage.files.values().next().expect("the new one");
    assert!(stored.bytes() == fs::read(&path).expect("a file"));
}

#[gpui_kit::test]
async fn cancelling_takes_all_of_it_back(cx: &mut TestAppContext) {
    let (folder, away) = (Folder::new("cancel"), Folder::new("cancel-files"));
    let server = FakeServer::start();
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().storage.cut_from = Some(1);
    let id = run.send_file("satu", &report(&away, 0));
    run.until("a part arrives", |_| server.world().storage.puts.len() == 1);
    run.until("it can be cancelled", |run| {
        run.is_shown(("cancel-upload", id.0))
    });
    run.click(("cancel-upload", id.0));
    run.until("the server hears of it", |_| {
        server.world().storage.dropped.len() == 1
    });
    assert!(run.data(|data| data.message(GENERAL, id).is_none()));
    server.world().storage.cut_from = None;
    run.post("dua");
    run.until_later("the next one arrives", |_| {
        !server.world().said(RAKIT).is_empty()
    });
    run.linger();
    let world = server.world();
    assert_eq!(world.said(RAKIT), ["dua"]);
    assert_eq!(
        (world.storage.files.len(), world.storage.dropped.len()),
        (0, 1)
    );
}

#[gpui_kit::test]
async fn without_room_the_person_keeps_words_and_files(cx: &mut TestAppContext) {
    let (folder, away) = (Folder::new("room"), Folder::new("room-files"));
    let server = FakeServer::start();
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().storage.is_full = true;
    let path = report(&away, 0);
    let id = run.send_file("satu", &path);
    run.until_later("it is told", |run| run.is_shown(("upload-again", id.0)));
    assert_eq!(run.problem(id), Some(UploadProblem::NoRoom));
    run.linger();
    let asked = server
        .world()
        .count(&format!("POST /v1/workspaces/{RAKIT}/files"));
    assert_eq!(asked, 1, "nobody tries again by themselves");
    // Back to where it was written, and from there once more.
    run.click(("upload-to-draft", id.0));
    let (words, files) = run.data(|data| {
        let draft = data.draft(PLACE).expect("a draft");
        let files = draft.files.iter().map(|it| it.source.clone());
        (draft.text.to_string(), files.collect::<Vec<_>>())
    });
    assert_eq!(words, "satu");
    assert_eq!(files, [FileSource::Path(path.as_path().into())]);
    let id = run.workspace.update(run.cx, |data, cx| {
        let files = data.take_draft(PLACE);
        cx.notify();
        data.post_with(GENERAL, "satu", files).expect("a message")
    });
    run.until_later("it is told again", |run| {
        run.is_shown(("upload-again", id.0))
    });
    server.world().storage.is_full = false;
    run.click(("upload-again", id.0));
    run.until_later("it arrives", |_| server.world().said(RAKIT) == ["satu"]);
}

#[gpui_kit::test]
async fn a_refused_message_goes_back_to_where_it_was_written(cx: &mut TestAppContext) {
    let (folder, away) = (Folder::new("refused"), Folder::new("refused-files"));
    let server = FakeServer::start();
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().storage.refuses = true;
    let path = report(&away, 0);
    let id = run.send_file("satu", &path);
    run.until_later("it is told", |run| run.is_shown("write-again"));
    assert!(run.is_shown("refused-files"));
    assert!(run.data(|data| data.message(GENERAL, id).is_none()));
    run.click("write-again");
    run.data(|data| {
        let draft = data.draft(PLACE).expect("a draft");
        assert_eq!(&*draft.text, "satu");
        let sources: Vec<_> = draft.files.iter().map(|it| it.source.clone()).collect();
        assert_eq!(sources, [FileSource::Path(path.as_path().into())]);
    });
    assert_eq!(run.remote(|remote, _| remote.left_unsent().len()), 0);
}

/// What was pasted is nowhere else, so the disk has it before anything goes.
#[gpui_kit::test]
async fn what_was_pasted_survives_a_kill_and_leaves_with_the_person(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let (folder, server) = (Folder::new("pasted"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().storage.cut_from = Some(0);
    run.workspace.update(run.cx, |data, cx| {
        assert_eq!(
            data.attach(PLACE, vec![NewFile::from_bytes("tempelan.png", PNG)]),
            1
        );
        let files = data.take_draft(PLACE);
        data.post_with(GENERAL, "", files).expect("a message");
        cx.notify();
    });
    run.until_later("room is asked for", |_| {
        server.world().storage.files.len() == 1
    });
    let left = folder.as_it_is("pasted-later");
    server.set_down(true);
    run.remote(|remote, _| {
        remote.session = None;
        remote.uploads = remote::uploads::Uploads::default();
    });
    run.cx.quit();

    server.world().storage.cut_from = None;
    server.set_down(false);
    let mut run = Run::open(later, &left, &server).await;
    run.live();
    run.until_later("it arrives", |_| server.world().said(RAKIT).len() == 1);
    let bytes = server
        .world()
        .storage
        .files
        .values()
        .map(super::super::server::Stored::bytes)
        .collect::<Vec<_>>();
    assert_eq!(bytes, [PNG]);
    let pasted = |folder: &Folder| {
        let files = fs::read_dir(folder.0.join("files")).into_iter().flatten();
        // The sample brings some of its own.
        let files = files.flatten().filter_map(|it| fs::read(it.path()).ok());
        files.filter(|it| it == PNG).count()
    };
    assert_ne!(pasted(&left), 0);
    run.linger();
    run.sign_out();
    run.until("nobody is in", Run::is_out);
    assert_eq!(pasted(&left), 0);
}

/// The server let go of the file between its last part and the message.
#[gpui_kit::test]
async fn a_file_that_the_server_forgot_goes_again(cx: &mut TestAppContext) {
    let (folder, away) = (Folder::new("forgot"), Folder::new("forgot-files"));
    let server = FakeServer::start();
    let mut run = sit_down(cx, &folder, &server).await;
    let commands = format!("POST /v1/workspaces/{RAKIT}/commands");
    server.world().hold(&commands);
    run.post("nol");
    run.until("the first one is on its way", |_| {
        server.world().count(&commands) == 1
    });
    run.send_file("satu", &report(&away, 0));
    run.until_later("all of it is there", |_| {
        server.world().storage.puts.len() == 3
    });
    server.world().storage.files.clear();
    server.release();
    run.until_later("it arrives", |_| {
        server.world().said(RAKIT) == ["nol", "satu"]
    });
    assert_eq!(server.world().storage.puts.len(), 6);
}

#[gpui_kit::test]
async fn pictures_stay_until_someone_may_not_see_them(cx: &mut TestAppContext) {
    const FILE: u64 = 40_000;
    let (folder, server) = (Folder::new("cache"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().storage.cut_gets = 1;
    server.world().share(RAKIT, FILE, "foto.png", PNG);
    run.until_later("the picture is kept", |_| folder.cached().len() == 1);
    assert_eq!(fs::read(&folder.cached()[0]).expect("a file"), PNG);
    let half = PNG.len() / 2;
    let gets = server.world().storage.gets.clone();
    assert_eq!(gets, [(FILE, None), (FILE, Some(format!("bytes={half}-")))]);

    // Another workspace has nothing to do with it.
    run.switch(TOKO);
    run.arrive(TOKO);
    run.live();
    assert_eq!(folder.cached().len(), 1);
    run.switch(RAKIT);
    run.arrive(RAKIT);
    run.live();
    run.linger();
    assert_eq!(server.world().storage.gets.len(), 2, "it is here already");

    server.world().close(RAKIT);
    run.until("nothing is left", |_| folder.cached().is_empty());
    assert!(run.data(|data| data.conversation(GENERAL).is_none()));
}

#[gpui_kit::test]
async fn signing_out_empties_the_cache(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("cache-out"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().share(RAKIT, 40_000, "foto.png", PNG);
    run.until_later("the picture is kept", |_| folder.cached().len() == 1);
    run.sign_out();
    run.until("nobody is in", Run::is_out);
    assert_eq!(folder.cached(), [] as [PathBuf; 0]);
    let left = fs::read_dir(folder.0.join("cache")).into_iter().flatten();
    assert_eq!(left.count(), 0);
}

#[gpui_kit::test]
async fn someone_who_is_out_keeps_no_picture(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("cache-gone"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().share(RAKIT, 40_000, "foto.png", PNG);
    run.until_later("the picture is kept", |_| folder.cached().len() == 1);
    server.world().remove(RAKIT, 1);
    run.until_later("nothing is left", |_| folder.cached().is_empty());
}

/// The first frame after a start comes before anybody can bring a picture.
#[gpui_kit::test]
async fn a_kept_picture_is_shown_after_a_start(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let (folder, server) = (Folder::new("cache-start"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().share(RAKIT, 40_000, "foto.png", PNG);
    run.until_later("the picture is kept", |_| folder.cached().len() == 1);
    let left = folder.as_it_is("cache-start-later");
    run.cx.quit();
    let mut run = Run::open(later, &left, &server).await;
    run.live();
    run.linger();
    // It would say why there is none.
    assert_eq!(run.label(("picture", 40_000_u64)), "foto.png");
    assert_eq!(server.world().storage.gets.len(), 1);
}

/// A part of a file that says where a picture was taken.
fn with_a_place(png: &[u8]) -> Vec<u8> {
    let words = b"tEXtComment\0GPS -6.2146 106.8451";
    let mut file = png[..33].to_vec();
    let length = u32::try_from(words.len() - 4).expect("small");
    file.extend(length.to_be_bytes());
    file.extend(words);
    let sum = words.iter().fold(u32::MAX, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            sum >> 1 ^ (0xEDB8_8320 * (sum & 1))
        })
    });
    file.extend((!sum).to_be_bytes());
    file.extend(&png[33..]);
    file
}

#[gpui_kit::test]
async fn photos_and_emoji_leave_without_what_a_camera_wrote(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("camera"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    let taken = with_a_place(PNG);
    let has_place = |bytes: &[u8]| bytes.windows(3).any(|it| it == b"GPS");
    assert!(has_place(&taken));

    // An emoji as the page takes it.
    let workspace = run.workspace.clone();
    let picture = Picture::read(taken.clone()).expect("a picture");
    run.act(|window, cx| {
        let page = cx.new(|cx| EmojiManager::new(workspace, window, cx));
        page.update(cx, |page, cx| {
            page.take("kopi", Ok(picture), window, cx);
            page.add(window, cx);
        });
    });
    // A photo as the dialog cuts it.
    fs::create_dir_all(&folder.0).expect("a folder");
    let path = folder.0.join("dari-kamera.png");
    fs::write(&path, &taken).expect("written");
    let renderer = run.cx.update(|cx| cx.svg_renderer());
    let image = inupm_ui::read_photo(&path, &renderer).expect("a picture");
    let photo = inupm_ui::Crop::new(&image).cut(&image).expect("a photo");
    run.workspace.update(run.cx, |data, cx| {
        data.set_my_photo(photo);
        cx.notify();
    });
    run.until_later("both are used", |_| {
        let world = server.world();
        world.storage.files.values().filter(|it| it.is_used).count() == 2
    });
    for file in server.world().storage.files.values() {
        assert!(!has_place(&file.bytes()), "{}", file.purpose);
        assert!(!file.name.contains("kamera"));
    }
    run.linger();
    let emoji = run.data(|data| {
        data.custom_emoji()
            .iter()
            .map(|it| it.name.to_string())
            .collect::<Vec<_>>()
    });
    assert_eq!(emoji, ["kopi"]);
    assert!(run.data(|data| data.member(data.me()).expect("me").photo.is_some()));
}

/// Without the capability there is no way in, and nothing is asked for.
#[gpui_kit::test]
async fn a_server_without_files_is_never_asked_for_any(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("without"), FakeServer::start());
    {
        let mut world = server.world();
        world.is_talking = true;
        offices(&mut world);
    }
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    assert!(!run.is_shown("attach-files"));
    let sections = run.data(|data| inupm_settings::Section::offered(data).collect::<Vec<_>>());
    assert!(!sections.contains(&inupm_settings::Section::Emoji));
    run.post("halo");
    run.until("it arrives", |_| server.world().said(RAKIT) == ["halo"]);
    let id = run.data(|data| {
        let chat = data.conversation(GENERAL).expect("the channel");
        let last = chat.messages.last().expect("a message");
        assert_eq!(last.delivery, Delivery::Sent);
        last.id
    });
    assert!(!run.is_shown(("cancel-upload", id.0)));
    let world = server.world();
    let asked = world
        .log
        .iter()
        .filter(|it| it.contains("/files") || it.contains("/search"));
    assert_eq!(asked.count(), 0);
}
