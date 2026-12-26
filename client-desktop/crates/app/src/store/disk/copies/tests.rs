use std::sync::Arc;

use inupm_domain::mock;

use super::*;
use crate::store::disk::{
    Work,
    tests::{Folder, work},
};

const SERVER: &str = "http://127.0.0.1:1";

fn copy(server: &str, me: u64) -> Replica {
    let workspace = ((1_u64 << 31) + 7).try_into().expect("an ID");
    Replica::new(Arc::from(server), workspace, me.try_into().expect("an ID"))
}

fn whose(copy: &Replica) -> (WorkspaceId, MemberId) {
    (copy.id_on_server(), copy.me().0.try_into().expect("an ID"))
}

#[test]
fn a_copy_comes_back_for_its_server_and_its_member_only() {
    let folder = Folder::new();
    let rani = copy(SERVER, 1);
    let mut disk = Disk::open(&folder.0);
    disk.save_copy(&rani).expect("save");
    assert!(disk.read_copy(SERVER, None).is_some());
    assert!(disk.read_copy(SERVER, Some(whose(&rani))).is_some());
    assert!(
        disk.read_copy(SERVER, Some(whose(&copy(SERVER, 2))))
            .is_none()
    );
    assert!(disk.read_copy("http://127.0.0.1:2", None).is_none());
}

#[cfg(unix)]
#[test]
fn nobody_else_can_read_a_copy() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = Folder::new();
    let mut disk = Disk::open(&folder.0);
    disk.save_copy(&copy(SERVER, 1)).expect("save");
    let path = last_of(&disk.copies(), SERVER).expect("a file");
    let mode = fs::metadata(path).expect("a file").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_damaged_copy_is_moved_aside_and_not_lost() {
    let folder = Folder::new();
    let mut disk = Disk::open(&folder.0);
    disk.save_copy(&copy(SERVER, 1)).expect("save");
    let path = last_of(&disk.copies(), SERVER).expect("a file");
    fs::write(&path, "{ half").expect("write");
    assert!(disk.read_copy(SERVER, None).is_none());
    assert!(!path.exists());
    let names = fs::read_dir(disk.copies()).expect("the folder");
    let names: Vec<_> = names.map(|it| it.expect("a file").file_name()).collect();
    assert_eq!(names.len(), 1);
    assert!(names[0].to_string_lossy().starts_with("damaged-1-"));
}

/// A workspace that knows more than its copy would send nothing of it, ever.
#[test]
fn without_the_copy_the_workspace_is_not_written_either() {
    let folder = Folder::new();
    let mut disk = Disk::open(&folder.0);
    // A file where the folder has to be.
    fs::write(disk.copies(), "").expect("write");
    let saved = disk.save(Work {
        copy: Some(copy(SERVER, 1)),
        ..work(mock::workspace(), 1)
    });
    assert!(saved.is_err());
    assert_eq!(folder.names(), ["lock", FOLDER]);
}

/// It can hold what was never sent.
#[cfg(unix)]
#[test]
fn a_copy_out_of_reach_is_never_written_over() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = Folder::new();
    Disk::open(&folder.0)
        .save_copy(&copy(SERVER, 1))
        .expect("save");
    let mut disk = Disk::open(&folder.0);
    let path = last_of(&disk.copies(), SERVER).expect("a file");
    let set = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("change the mode");
    };
    set(&path, 0o000);
    // Nor can it be moved aside.
    set(&disk.copies(), 0o500);
    assert!(disk.read_copy(SERVER, None).is_none());
    set(&disk.copies(), 0o700);
    assert!(disk.save_copy(&copy(SERVER, 1)).is_err());

    assert!(disk.read_copy(SERVER, None).is_none());
    assert!(!path.exists());
    let aside = disk.copies().join(format!(
        "damaged-1-{}",
        path.file_name().expect("a name").to_string_lossy()
    ));
    set(&aside, 0o600);
    let kept = fs::read(aside).expect("the old copy");
    assert!(Replica::read(&kept).is_ok());
    disk.save_copy(&copy(SERVER, 1)).expect("save");
}
