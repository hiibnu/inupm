use std::time::UNIX_EPOCH;

use inupm_domain::{ConversationId, DraftPlace, NewFile};

use super::{
    super::tests::{Folder, fill, saying, work},
    *,
};

const LAUNCH: ConversationId = ConversationId(1);
/// A name that we give to four bytes, whatever they are.
const UNUSED: &str = "0123456789abcdef-4.png";

fn later() -> SystemTime {
    SystemTime::now() + YOUNGEST + Duration::from_secs(60)
}

/// Two versions, and a pasted file that neither of them uses.
fn folder() -> Folder {
    let folder = Folder::new();
    fill(&folder, &["satu", "dua"]);
    put(&folder, UNUSED);
    folder
}

fn put(folder: &Folder, name: &str) {
    fs::write(folder.0.join(FILES).join(name), b"lama").expect("write");
}

fn pasted(folder: &Folder) -> Vec<String> {
    let entries = fs::read_dir(folder.0.join(FILES)).expect("the files");
    let names = entries.map(|it| it.expect("an entry").file_name());
    let mut names: Vec<_> = names.map(|it| it.to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// Starts once, long after everything was written.
fn tidy(folder: &Folder) -> usize {
    tidy_at(folder, later())
}

fn tidy_at(folder: &Folder, now: SystemTime) -> usize {
    let mut disk = Disk::open(&folder.0);
    let data = disk.load(SystemTime::now()).workspace;
    disk.tidy(&data.unwrap_or_else(|| saying("contoh")), now)
}

/// Nothing goes, and whatever was there still is.
fn assert_all_stays(folder: &Folder, why: &str) {
    let before = pasted(folder);
    assert_eq!(tidy(folder), 0, "{why}");
    assert_eq!(pasted(folder), before, "{why}");
}

/// Keeps a version with a picture under a name, and returns the name of the
/// picture.
fn keep_version_with_picture(folder: &Folder, name: &str) -> String {
    let files = folder.0.join(FILES);
    let mut data = saying("dengan gambar");
    let picture = NewFile::from_bytes("a.png", *b"gambar");
    data.attach(DraftPlace::Chat(LAUNCH), vec![picture]);
    let snapshot = data.snapshot(&files);
    let mut pasted = snapshot.pasted.iter();
    let picture = pasted.find(|it| it.bytes.as_deref() == Some(b"gambar".as_slice()));
    let picture = picture.expect("the picture").name.to_string();
    fs::write(files.join(&picture), b"gambar").expect("write");
    fs::write(folder.0.join(name), snapshot.to_bytes(UNIX_EPOCH, &[])).expect("write");
    picture
}

#[test]
fn an_unused_old_file_goes_and_everything_else_stays() {
    let folder = folder();
    let mut kept = pasted(&folder);
    kept.retain(|name| name != UNUSED);
    assert!(!kept.is_empty(), "the sample has pictures");
    let names = folder.names();
    assert_eq!(tidy(&folder), 1);
    assert_eq!(pasted(&folder), kept);
    assert_eq!(folder.names(), names);
}

#[test]
fn a_file_stays_for_thirty_days() {
    let folder = folder();
    let now = SystemTime::now();
    let early = now + YOUNGEST - Duration::from_secs(3600);
    for time in [UNIX_EPOCH, now, early] {
        assert_eq!(tidy_at(&folder, time), 0);
    }
    // One that was changed lately is young again.
    let path = folder.0.join(FILES).join(UNUSED);
    let file = fs::File::options().write(true).open(&path).expect("it");
    file.set_modified(later()).expect("a time");
    assert_eq!(tidy(&folder), 0);
    file.set_modified(now).expect("a time");
    assert_eq!(tidy(&folder), 1);
}

#[test]
fn only_plain_files_with_our_names_go() {
    let folder = folder();
    let files = folder.0.join(FILES);
    for name in [
        "foto.png",
        "0123456789abcdef-5.png",
        "0123456789ABCDEF-4.png",
    ] {
        put(&folder, name);
    }
    put(&folder, "0123456789abcdee-4.png.new");
    // Neither of these is a file, although the name fits what it is.
    let rename = |from: &str, sum: &str| {
        let len = fs::symlink_metadata(files.join(from)).expect("it").len();
        fs::rename(files.join(from), files.join(format!("{sum}-{len:x}"))).expect("renamed");
    };
    fs::create_dir(files.join("folder")).expect("a folder");
    rename("folder", "1123456789abcdef");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(files.join("foto.png"), files.join("link")).expect("a link");
        rename("link", "2123456789abcdef");
    }
    let mut kept = pasted(&folder);
    kept.retain(|name| name != UNUSED);
    assert_eq!(tidy(&folder), 1);
    assert_eq!(pasted(&folder), kept);
}

#[cfg(unix)]
#[test]
fn a_link_in_the_place_of_the_folder_is_left_alone() {
    let (folder, elsewhere) = (folder(), Folder::new());
    let files = folder.0.join(FILES);
    fs::create_dir_all(&elsewhere.0).expect("a folder");
    fs::rename(&files, elsewhere.0.join(FILES)).expect("moved");
    std::os::unix::fs::symlink(elsewhere.0.join(FILES), &files).expect("a link");
    assert_all_stays(&folder, "it is not our folder any more");
}

#[test]
fn only_the_copy_that_holds_the_lock_tidies() {
    let folder = folder();
    let mut first = Disk::open(&folder.0);
    assert_all_stays(&folder, "another copy has the folder");

    let data = first.load(SystemTime::now()).workspace.expect("it");
    let last = super::super::Work {
        is_last: true,
        ..work(data.clone(), 1)
    };
    first.save(last).expect("save");
    assert_eq!(first.tidy(&data, later()), 0, "it let go of the folder");
    assert!(pasted(&folder).contains(&UNUSED.to_owned()));
}

#[test]
fn it_happens_once_per_start_and_only_after_reading() {
    let folder = folder();
    let mut disk = Disk::open(&folder.0);
    assert_eq!(disk.tidy(&saying("contoh"), later()), 0);
    let data = disk.load(SystemTime::now()).workspace.expect("it");
    assert_eq!(disk.tidy(&data, SystemTime::now()), 0);
    assert_eq!(disk.tidy(&data, later()), 0, "that was the one time");
    drop(disk);
    assert_eq!(tidy(&folder), 1);
}

#[test]
fn both_versions_have_to_be_whole() {
    for name in [MAIN, PREVIOUS] {
        let folder = folder();
        folder.damage(name);
        assert_all_stays(&folder, name);

        let folder = self::folder();
        fs::remove_file(folder.0.join(name)).expect("there");
        assert_all_stays(&folder, name);
    }
}

#[test]
fn a_start_with_trouble_removes_nothing_even_after_a_save() {
    let folder = folder();
    fs::remove_file(folder.0.join(MAIN)).expect("there");
    let mut disk = Disk::open(&folder.0);
    let loaded = disk.load(SystemTime::now());
    assert!(loaded.trouble.is_some());
    let data = loaded.workspace.expect("the version before");
    disk.save(work(data.clone(), 1)).expect("save");
    assert_eq!(disk.tidy(&data, later()), 0);
    drop(disk);
    assert_eq!(tidy(&folder), 1, "the next start is a good one");
}

#[test]
fn what_a_version_or_a_copy_needs_stays() {
    for name in [PREVIOUS, "workspace-replaced-1.inupm", "ekspor saya.inupm"] {
        let folder = folder();
        let picture = keep_version_with_picture(&folder, name);
        assert_eq!(tidy(&folder), 1, "{name}");
        assert!(pasted(&folder).contains(&picture), "{name}");
        // Nothing else needed it.
        if name != PREVIOUS {
            fs::remove_file(folder.0.join(name)).expect("there");
            assert_eq!(tidy(&folder), 1, "{name}");
            assert!(!pasted(&folder).contains(&picture), "{name}");
        }
    }
}

#[test]
fn anything_unknown_in_the_folder_keeps_all() {
    for name in [
        "workspace-damaged-1.inupm",
        "workspace-newer-1.inupm",
        "workspace-replaced-1.inupm.new",
        "cadangan.zip",
    ] {
        let folder = folder();
        fs::write(folder.0.join(name), b"rusak").expect("write");
        assert_all_stays(&folder, name);
    }
    let folder = folder();
    fs::create_dir(folder.0.join("cadangan")).expect("a folder");
    assert_all_stays(&folder, "a folder may hold copies");

    // These are known and need nothing.
    fs::remove_dir(folder.0.join("cadangan")).expect("there");
    for name in [PREFERENCES, SESSION, FINDER, RUNNING, RUNNING_SOON] {
        fs::write(folder.0.join(name), b"apa saja").expect("write");
    }
    assert_eq!(tidy(&folder), 1);
}

#[test]
fn what_is_on_screen_or_came_since_the_start_stays() {
    let folder = folder();
    let old = NewFile::from_bytes("a.png", *b"gambar");
    let place = DraftPlace::Chat(LAUNCH);
    let mut disk = Disk::open(&folder.0);
    let read = disk.load(SystemTime::now()).workspace.expect("it");
    let mut data = read.clone();
    data.attach(place, vec![old]);
    let files = folder.0.join(FILES);
    let snapshot = data.snapshot(&files);
    for file in &snapshot.pasted {
        if let Some(bytes) = &file.bytes {
            fs::write(files.join(&*file.name), bytes).expect("write");
        }
    }
    let count = pasted(&folder).len();
    // Only the workspace in memory knows it.
    assert_eq!(disk.tidy(&data, later()), 1);
    assert_eq!(pasted(&folder).len(), count - 1);

    // It was saved and taken out again, but undo could bring it back.
    drop(disk);
    put(&folder, UNUSED);
    let mut disk = Disk::open(&folder.0);
    disk.load(SystemTime::now());
    disk.save(work(data, 1)).expect("save");
    disk.save(work(read.clone(), 2)).expect("save");
    disk.save(work(saying("tiga"), 3)).expect("save");
    assert_eq!(disk.tidy(&read, later()), 1);
    assert_eq!(pasted(&folder).len(), count - 1);
}

#[test]
fn the_files_of_an_import_stay() {
    let (folder, there) = (folder(), Folder::new());
    let mut disk = Disk::open(&folder.0);
    let data = disk.load(SystemTime::now()).workspace.expect("it");
    let mut other = saying("impor");
    let picture = NewFile::from_bytes("a.png", *b"gambar");
    other.attach(DraftPlace::Chat(LAUNCH), vec![picture]);
    fs::create_dir_all(&there.0).expect("a folder");
    let path = there.0.join("ekspor.inupm");
    super::super::export(&other, &folder.0.join(FILES), &path).expect("written");
    let bytes = fs::read(path).expect("it");
    let files = folder.0.join(FILES);
    let import = inupm_domain::SavedFile::read(&bytes, &files).expect("an export");
    disk.take_files(&import).expect("the files");
    let count = pasted(&folder).len();
    assert_eq!(disk.tidy(&data, later()), 1);
    assert_eq!(pasted(&folder).len(), count - 1);
}

#[test]
fn a_picture_that_is_pasted_again_is_young_again() {
    let folder = folder();
    let mut data = saying("lagi");
    let picture = NewFile::from_bytes("a.png", *b"gambar");
    data.attach(DraftPlace::Chat(LAUNCH), vec![picture]);
    let name = keep_version_with_picture(&folder, "workspace-replaced-1.inupm");
    let path = folder.0.join(FILES).join(name);
    let file = fs::File::options().write(true).open(&path).expect("it");
    file.set_modified(UNIX_EPOCH).expect("a time");

    let start = SystemTime::now() - Duration::from_secs(60);
    let mut disk = Disk::open(&folder.0);
    disk.load(SystemTime::now());
    disk.save(work(data, 1)).expect("save");
    let modified = fs::metadata(&path).and_then(|it| it.modified());
    assert!(modified.expect("a time") > start);
}
