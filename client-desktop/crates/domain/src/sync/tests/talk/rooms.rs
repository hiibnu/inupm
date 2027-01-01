//! Section 111 of the contract: rooms that meetings take.

use inupm_protocol::{RefusalReason, limits};

use super::meetings::{Team, plan};
use crate::{ChannelDraft, MeetingPlan, MeetingProblem, NameProblem, RoomId, Workspace};

fn in_room(data: &Workspace, room: RoomId, ahead: u32) -> MeetingPlan {
    MeetingPlan {
        room: Some(room),
        ..plan(data, "Cek rak", ahead)
    }
}

fn names(data: &Workspace) -> Vec<&str> {
    data.own_rooms().iter().map(|it| &*it.name).collect()
}

#[test]
fn only_whoever_runs_the_workspace_sets_rooms_up() {
    let mut team = Team::new();
    let id = team.rani.act(|it| it.create_room("  Ruang   Lantai 2 "));
    let id = id.expect("a free name");
    team.rani.act(|it| it.create_room("aula").expect("free"));
    let data = &team.rani.root;
    let most = "a".repeat(limits::MEETING_ROOM_NAME);
    let problem = |name: &str| data.check_room_name(name, None).err();
    assert_eq!(problem(&most), None);
    assert_eq!(problem(&format!("{most}a")), Some(NameProblem::TooLong));
    assert_eq!(problem(" \0 "), Some(NameProblem::Missing));
    assert_eq!(problem("AULA"), Some(NameProblem::Taken));
    team.meet();
    for device in [&team.rani, &team.dewi, &team.laptop] {
        assert_eq!(names(&device.root), ["aula", "Ruang Lantai 2"]);
    }
    let made = team.dewi.act(|it| it.create_room("Dapur"));
    assert_eq!(made, Err(NameProblem::NotAllowed));
    assert!(!team.dewi.act(|it| it.delete_room(id)));

    let renamed = team.rani.act(|it| it.rename_room(id, "Studio"));
    assert_eq!(renamed, Ok(()));
    team.meet();
    assert_eq!(names(&team.dewi.root), ["aula", "Studio"]);
    assert_eq!(team.rani.refused, []);
}

#[test]
fn a_room_is_taken_by_meetings_that_nobody_else_sees() {
    let mut team = Team::new();
    let room = team.rani.act(|it| it.create_room("Aula")).expect("free");
    let draft = ChannelDraft {
        name: "sendiri".into(),
        is_private: true,
        ..ChannelDraft::default()
    };
    let hidden = team.rani.act(|it| it.create_channel(&draft)).expect("free");
    let wanted = in_room(&team.rani.root, room, 60);
    let first = team
        .rani
        .act(|it| it.plan_meeting(hidden, wanted.clone()))
        .expect("the room is free");
    team.meet();
    let chat = team.chat;
    let data = &team.dewi.root;
    assert!(data.any_meeting(first).is_none());
    assert_eq!(data.meeting_rooms(&wanted, None), [(room, false)]);
    let refused = team
        .dewi
        .act(|it| it.plan_meeting(chat, in_room(it, room, 75)));
    assert_eq!(refused, Err(MeetingProblem::RoomTaken));
    // One begins when the other ends.
    let next = team
        .dewi
        .act(|it| it.plan_meeting(chat, in_room(it, room, 90)))
        .expect("the room is free again");
    // It may move as long as it is in its own way alone.
    let moved = team
        .dewi
        .act(|it| it.edit_meeting(next, in_room(it, room, 95)));
    moved.expect("still free");
    team.meet();
    assert_eq!(team.rani.root.meeting(next).expect("it").room, Some(room));
    assert!(team.rani.act(|it| it.cancel_meeting(first)));
    team.meet();
    assert_eq!(team.dewi.root.meeting_rooms(&wanted, None), [(room, true)]);

    // Without a room now, because Dewi was faster.
    let faster = team
        .dewi
        .act(|it| it.plan_meeting(chat, in_room(it, room, 60)));
    faster.expect("free");
    team.meet();
    assert!(team.rani.act(|it| it.restore_meeting(first)));
    team.meet();
    assert_eq!(team.rani.root.meeting(first).expect("it").room, None);
    assert!(team.rani.refused.is_empty() && team.dewi.refused.is_empty());
}

#[test]
fn the_second_one_who_takes_a_room_at_once_hears_why_not() {
    let mut team = Team::new();
    let chat = team.chat;
    let room = team.rani.act(|it| it.create_room("Aula")).expect("free");
    team.meet();
    let first = team
        .rani
        .act(|it| it.plan_meeting(chat, in_room(it, room, 60)))
        .expect("free as far as Rani knows");
    let second = team
        .dewi
        .act(|it| it.plan_meeting(chat, in_room(it, room, 60)))
        .expect("free as far as Dewi knows");
    team.meet();
    assert_eq!(team.dewi.refused[0].reason, RefusalReason::Taken);
    let data = &team.dewi.root;
    assert!(data.meeting(second).is_none());
    assert_eq!(data.meeting(first).expect("it").room, Some(room));
}

#[test]
fn a_room_returns_with_its_meetings() {
    let mut team = Team::new();
    let chat = team.chat;
    let room = team.rani.act(|it| it.create_room("Aula")).expect("free");
    let kept = team
        .rani
        .act(|it| it.plan_meeting(chat, in_room(it, room, 60)))
        .expect("free");
    team.meet();
    assert!(team.rani.act(|it| it.delete_room(room)));
    team.meet();
    let data = &team.dewi.root;
    assert_eq!(names(data), [] as [&str; 0]);
    assert_eq!(data.bookable_rooms(), []);
    // Whoever still had it open plans without it.
    let without = team
        .dewi
        .act(|it| it.plan_meeting(chat, in_room(it, room, 60)))
        .expect("a meeting");
    assert_eq!(team.dewi.root.meeting(without).expect("it").room, None);
    team.meet();

    team.rani.restart();
    assert!(team.rani.act(|it| it.restore_room(room)));
    team.meet();
    let data = &team.dewi.root;
    assert_eq!(names(data), ["Aula"]);
    assert_eq!(data.meeting(kept).expect("it").room, Some(room));
    assert_eq!(
        data.meeting_rooms(&in_room(data, room, 60), None),
        [(room, false)]
    );
    assert!(team.rani.refused.is_empty() && team.dewi.refused.is_empty());
}
