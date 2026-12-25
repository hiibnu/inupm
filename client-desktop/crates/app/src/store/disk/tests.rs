use std::{
    env, process,
    sync::atomic::{AtomicUsize, Ordering},
    time::UNIX_EPOCH,
};

use inupm_domain::{ConversationId, mock};

use super::*;

const LAUNCH: ConversationId = ConversationId(1);

/// A folder of this test alone, which goes with it.
pub(super) struct Folder(pub(super) PathBuf);

impl Folder {
    pub(super) fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        Self(env::temp_dir().join(format!("inupm-disk-{}-{number}", process::id())))
    }

    pub(super) fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).expect("the folder");
        let names = entries.map(|it| it.expect("an entry").file_name());
        let mut names: Vec<_> = names.map(|it| it.to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    pub(super) fn damage(&self, name: &str) {
        let path = self.0.join(name);
        let mut bytes = fs::read(&path).expect("the file");
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0x40;
        fs::write(path, bytes).expect("write");
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // An error means the test never wrote anything.
        _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn saying(words: &str) -> Workspace {
    let mut data = mock::workspace();
    data.post(LAUNCH, words).expect("a message");
    data
}

fn last_words(data: &Workspace) -> String {
    let chat = data.conversation(LAUNCH).expect("the channel");
    let last = chat.messages.iter().rfind(|it| it.is_said());
    last.expect("a message").body.to_string()
}

pub(super) fn work(workspace: Workspace, turn: u64) -> Work {
    Work {
        workspace: Some(workspace),
        turn,
        ..Work::default()
    }
}

/// Saves one version after the other, and lets the folder go.
pub(super) fn fill(folder: &Folder, words: &[&str]) {
    let mut disk = Disk::open(&folder.0);
    for (turn, words) in (1..).zip(words) {
        disk.save(work(saying(words), turn)).expect("save");
    }
}

fn load(folder: &Folder) -> (Option<String>, Option<Trouble>) {
    let loaded = Disk::open(&folder.0).load(SystemTime::now());
    (loaded.workspace.as_ref().map(last_words), loaded.trouble)
}

#[test]
fn the_last_version_comes_back_and_one_before_it_stays() {
    let folder = Folder::new();
    assert_eq!(load(&folder), (None, None));
    fill(&folder, &["satu", "dua", "tiga"]);
    let files = ["files", LOCK, PREVIOUS, MAIN].map(str::to_owned);
    assert_eq!(folder.names(), files);
    assert_eq!(load(&folder), (Some("tiga".into()), None));
    fs::rename(folder.0.join(PREVIOUS), folder.0.join(MAIN)).expect("the older one");
    assert_eq!(load(&folder), (Some("dua".into()), None));
}

#[test]
fn a_damaged_file_is_set_aside_and_its_copy_opens() {
    let folder = Folder::new();
    fill(&folder, &["satu", "dua"]);
    folder.damage(MAIN);
    let damaged = fs::read(folder.0.join(MAIN)).expect("it");
    assert_eq!(load(&folder), (Some("satu".into()), Some(Trouble::Older)));
    let aside = folder.0.join("workspace-damaged-1.inupm");
    assert_eq!(fs::read(&aside).expect("the damaged file"), damaged);

    // The next save makes everything whole again.
    fill(&folder, &["tiga"]);
    assert_eq!(load(&folder), (Some("tiga".into()), None));

    folder.damage(MAIN);
    folder.damage(PREVIOUS);
    assert_eq!(load(&folder), (None, Some(Trouble::Damaged)));
    assert!(aside.exists());
    let count = folder
        .names()
        .into_iter()
        .filter(|it| it.contains("damaged"));
    assert_eq!(count.count(), 3);
    assert_eq!(load(&folder), (None, None));
}

#[test]
fn an_empty_or_cut_off_file_is_damaged_too() {
    let folder = Folder::new();
    fill(&folder, &["satu", "dua"]);
    fs::write(folder.0.join(MAIN), b"").expect("write");
    assert_eq!(load(&folder), (Some("satu".into()), Some(Trouble::Older)));
}

#[test]
fn a_file_of_a_later_version_is_kept_for_it() {
    let folder = Folder::new();
    fill(&folder, &["satu"]);
    let path = folder.0.join(MAIN);
    let mut later = fs::read(&path).expect("the file");
    later[6] = 9;
    fs::write(&path, &later).expect("write");
    assert_eq!(load(&folder), (None, Some(Trouble::Newer)));
    let aside = folder.0.join("workspace-newer-1.inupm");
    assert_eq!(fs::read(aside).expect("it"), later);
}

#[test]
fn what_cannot_be_read_is_never_replaced() {
    let folder = Folder::new();
    // A folder in the place of the file cannot be read as one.
    fs::create_dir_all(folder.0.join(MAIN)).expect("a folder");
    let mut disk = Disk::open(&folder.0);
    let loaded = disk.load(SystemTime::now());
    assert!(loaded.workspace.is_none());
    assert_eq!(loaded.trouble, Some(Trouble::Unreadable));
    disk.save(work(saying("satu"), 1)).expect("nothing to do");
    assert!(folder.0.join(MAIN).is_dir());
}

#[test]
fn a_second_application_reads_and_never_writes() {
    let folder = Folder::new();
    fill(&folder, &["satu"]);
    let first = Disk::open(&folder.0);
    let mut second = Disk::open(&folder.0);
    let loaded = second.load(SystemTime::now());
    assert_eq!(loaded.trouble, Some(Trouble::Busy));
    assert_eq!(
        loaded.workspace.as_ref().map(last_words),
        Some("satu".into())
    );
    second.save(work(saying("dua"), 1)).expect("nothing to do");
    drop((first, second));
    assert_eq!(load(&folder), (Some("satu".into()), None));
}

#[test]
fn an_overtaken_save_changes_nothing() {
    let folder = Folder::new();
    let mut disk = Disk::open(&folder.0);
    disk.save(work(saying("baru"), 5)).expect("save");
    disk.save(work(saying("lama"), 4)).expect("skip");
    disk.save(Work {
        is_last: true,
        ..work(saying("terakhir"), 6)
    })
    .expect("save");
    // The end lets the folder go although the value still lives.
    assert_eq!(load(&folder), (Some("terakhir".into()), None));
}

#[test]
fn the_same_content_is_not_written_twice() {
    let folder = Folder::new();
    let mut disk = Disk::open(&folder.0);
    let data = saying("satu");
    disk.save(work(data.clone(), 1)).expect("save");
    let path = folder.0.join(MAIN);
    fs::remove_file(&path).expect("remove it");
    disk.save(work(data.clone(), 2)).expect("skip");
    assert!(!path.exists());
    // The end writes it for the clock.
    disk.save(Work {
        is_last: true,
        ..work(data, 3)
    })
    .expect("save");
    assert!(path.exists());
}

#[test]
fn a_full_disk_leaves_the_old_file() {
    let folder = Folder::new();
    fill(&folder, &["satu"]);
    let mut disk = Disk::open(&folder.0);
    // Something in the way of the draft stands for a disk that refuses.
    let draft = folder.0.join("workspace.inupm.new");
    fs::create_dir(&draft).expect("in the way");
    disk.save(work(saying("dua"), 1)).expect_err("no draft");
    drop(disk);
    assert_eq!(load(&folder), (Some("satu".into()), None));
    fs::remove_dir(draft).expect("clear");
    fill(&folder, &["tiga"]);
    assert_eq!(load(&folder), (Some("tiga".into()), None));
}

#[test]
fn an_export_carries_what_was_pasted() {
    let (here, there) = (Folder::new(), Folder::new());
    fill(&here, &["satu"]);
    let pasted = fs::read_dir(files_in(&here.0)).expect("files").count();
    assert!(pasted > 0);
    let data = Disk::open(&here.0).load(SystemTime::now()).workspace;
    let export_file = here.0.join("ekspor.inupm");
    let missing = export(&data.expect("it"), &files_in(&here.0), &export_file);
    assert_eq!(missing.expect("written"), 0);

    let mut disk = Disk::open(&there.0);
    let bytes = fs::read(export_file).expect("the export");
    let file = SavedFile::read(&bytes, &files_in(&there.0)).expect("an export");
    assert_eq!(file.names(mock::ACCOUNT).len(), 2);
    disk.take_files(&file).expect("the files");
    let (data, _) = file.resume(UNIX_EPOCH);
    assert_eq!(last_words(&data), "satu");
    let moved = fs::read_dir(files_in(&there.0)).expect("files").count();
    assert_eq!(moved, pasted);
}

#[test]
fn copies_never_replace_each_other() {
    let folder = Folder::new();
    let mut disk = Disk::open(&folder.0);
    disk.keep_copy(&saying("satu")).expect("a copy");
    disk.keep_copy(&saying("dua")).expect("a copy");
    let names = folder.names();
    let copies: Vec<_> = names.iter().filter(|it| it.contains("replaced")).collect();
    assert_eq!(
        copies,
        ["workspace-replaced-1.inupm", "workspace-replaced-2.inupm"]
    );
}

#[test]
fn a_later_save_without_a_workspace_does_not_drop_one() {
    let folder = Folder::new();
    let mut disk = Disk::open(&folder.0);
    // The later one came first, and only knows what is on screen.
    disk.save(Work {
        texts: vec![(SESSION, "baru".into())],
        turn: 2,
        ..Work::default()
    })
    .expect("save");
    disk.save(Work {
        texts: vec![(SESSION, "lama".into())],
        ..work(saying("satu"), 1)
    })
    .expect("save");
    assert_eq!(disk.text(SESSION), Some("baru".into()));
    drop(disk);
    assert_eq!(load(&folder), (Some("satu".into()), None));
}

#[test]
fn a_folder_that_was_removed_comes_back_whole() {
    let folder = Folder::new();
    let mut disk = Disk::open(&folder.0);
    disk.save(work(saying("satu"), 1)).expect("save");
    let pasted = fs::read_dir(files_in(&folder.0)).expect("files").count();
    fs::remove_dir_all(&folder.0).expect("remove it");
    disk.save(work(saying("dua"), 2)).expect("save");
    let files = fs::read_dir(files_in(&folder.0)).expect("files").count();
    assert_eq!(files, pasted);
}

#[cfg(unix)]
#[test]
fn a_folder_that_may_not_be_changed_keeps_what_it_has() {
    use std::os::unix::fs::PermissionsExt;

    let folder = Folder::new();
    fill(&folder, &["satu"]);
    let allow = |mode| {
        fs::set_permissions(&folder.0, fs::Permissions::from_mode(mode)).expect("permissions");
    };
    allow(0o500);
    let mut disk = Disk::open(&folder.0);
    let loaded = disk.load(SystemTime::now());
    assert_eq!(
        loaded.workspace.as_ref().map(last_words),
        Some("satu".into())
    );
    disk.save(work(saying("dua"), 1)).expect_err("not allowed");
    allow(0o700);
    // The next change is saved as soon as it can be.
    disk.save(work(saying("tiga"), 2)).expect("save");
    drop(disk);
    assert_eq!(load(&folder), (Some("tiga".into()), None));
}
