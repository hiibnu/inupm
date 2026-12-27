//! Sections 58 to 60: teams, the sidebar, and views.

use super::*;
use crate::{
    MemberId, NameProblem, RowOrder, RowSpot,
    sync::Bin,
    views::{Layout, ViewSetup},
};

#[test]
fn a_team_is_changed_by_two_people_and_taken_back() {
    let (mut server, mut all) = company();
    let (rani, dewi, budi) = (MemberId(RANI), MemberId(DEWI), MemberId(3));
    let id = all[0].act(|it| it.create_team("gudang", &[rani]));
    let id = id.expect("a free name");
    meet(&mut server, &mut all);
    let before = all[0].act(|it| it.change_team(id, "logistik", &[rani, budi]));
    let before = before.expect("fits").expect("changed");
    all[2]
        .act(|it| it.change_team(id, "gudang", &[rani, dewi]))
        .expect("fits");
    meet(&mut server, &mut all);
    let team = all[1].root.team(id).expect("it is there");
    let mut members = team.members.clone();
    members.sort_unstable();
    assert_eq!(
        (&*team.name, &members[..]),
        ("logistik", &[rani, dewi, budi][..])
    );

    // Only what Rani did herself goes back.
    assert!(all[0].act(|it| it.restore_team(&before)));
    meet(&mut server, &mut all);
    assert_eq!(&*all[2].root.team(id).expect("it").name, "gudang");

    let gone = all[0].act(|it| it.delete_team(id)).expect("it was there");
    meet(&mut server, &mut all);
    assert_eq!(all[2].root.teams().len(), 0);
    all[0].restart();
    assert!(all[0].act(|it| it.restore_team(&gone)));
    meet(&mut server, &mut all);
    assert_eq!(all[2].root.teams().len(), 1);
}

#[test]
fn the_second_team_with_a_name_is_refused() {
    let (mut server, mut all) = company();
    for client in [0, 2] {
        let made = all[client].act(|it| it.create_team("gudang", &[MemberId(RANI)]));
        made.expect("a free name here");
    }
    meet(&mut server, &mut all);
    assert_eq!(all[2].reasons(), [RefusalReason::Taken]);
    assert!(all[2].refused[0].is_worth_telling());
    assert_eq!(all[2].root.teams().len(), 1);
    let taken = all[2].root.check_team_name("gudang", None);
    assert_eq!(taken, Err(NameProblem::Taken));
}

#[test]
fn a_section_that_two_devices_make_is_one() {
    let (mut server, mut all) = company();
    let chats = [chat(GENERAL), chat(MONEY)];
    for (ix, name) in ["Klien", "klien"].into_iter().enumerate() {
        all[ix].act(|it| {
            let id = it.create_section(name).expect("a free name");
            it.move_to_section(chats[ix], Some(id));
            it.set_folded(Shelf::Section(id), true);
        });
    }
    all[0].settle(&mut server);
    // It also counts for what was done later without a connection.
    all[1].act(|it| {
        let id = it.sections()[0].id;
        it.move_to_section(chat(LUNCH), Some(id));
        it.set_row_order(Shelf::Section(id), RowOrder::Name);
    });
    meet(&mut server, &mut all);
    let [section] = all[1].root.sections() else {
        panic!("one section");
    };
    let shelf = Shelf::Section(section.id);
    for id in chats {
        let chat = all[1].root.conversation(id).expect("in sight");
        assert_eq!(all[1].root.shelf(chat), shelf);
    }
    assert!(all[1].root.is_folded(shelf));
    assert_eq!(all[0].root.row_order(shelf), RowOrder::Name);
    assert_eq!(all[1].refused, []);
    assert_eq!(all[2].root.sections(), []);
}

/// The undo still names the section that became the other one.
#[test]
fn a_section_that_became_another_one_can_be_made_after_all() {
    let (mut server, mut all) = company();
    all[0].act(|it| it.create_section("Klien")).expect("free");
    all[1].act(|it| it.create_section("Klien")).expect("free");
    let own = all[1].root.sections()[0].id;
    let undo = all[1].root.clone().delete_section(own).expect("it");
    meet(&mut server, &mut all);
    let there = all[1].root.sections()[0].id;
    assert_ne!(there, own);
    all[0].act(|it| it.delete_section(there)).expect("it");
    meet(&mut server, &mut all);
    // A device that was new meanwhile does not hold what was deleted.
    all[1].replica.bin = Bin::default();
    all[1].act(|it| {
        it.restore_section(undo);
        it.move_to_section(chat(GENERAL), Some(own));
    });
    meet(&mut server, &mut all);
    for client in &mut all[..2] {
        let shown: Vec<_> = client.root.sections().iter().map(|it| it.id).collect();
        assert_eq!(shown, [own]);
        let chat = client.root.conversation(chat(GENERAL)).expect("in sight");
        assert_eq!(client.root.shelf(chat), Shelf::Section(own));
        assert_eq!(client.refused, []);
    }
    // It can go and return like any other.
    let undo = all[1].act(|it| it.delete_section(own)).expect("it");
    meet(&mut server, &mut all);
    all[1].act(|it| it.restore_section(undo));
    meet(&mut server, &mut all);
    let shown: Vec<_> = all[0].root.sections().iter().map(|it| it.id).collect();
    assert_eq!(shown, [own]);
}

#[test]
fn a_deleted_section_returns_with_its_conversations() {
    let (mut server, mut all) = company();
    let [one, two] = ["Klien", "Tim"].map(|name| {
        let id = all[0].act(|it| it.create_section(name));
        id.expect("a free name")
    });
    all[0].act(|it| it.move_to_section(chat(GENERAL), Some(one)));
    all[0].act(|it| it.set_starred(chat(GENERAL), true));
    meet(&mut server, &mut all);
    let gone = all[0].act(|it| it.delete_section(one)).expect("it");
    meet(&mut server, &mut all);
    assert_eq!(all[1].root.sections().len(), 1);
    all[0].act(|it| it.restore_section(gone));
    meet(&mut server, &mut all);
    let order: Vec<_> = all[1].root.sections().iter().map(|it| it.id).collect();
    assert_eq!(order, [one, two]);
    all[1].act(|it| it.set_starred(chat(GENERAL), false));
    let shown = all[1].root.conversation(chat(GENERAL)).expect("in sight");
    assert_eq!(all[1].root.shelf(shown), Shelf::Section(one));
    assert!(all[1].act(|it| it.place_section(two, Some(one))));
    meet(&mut server, &mut all);
    let order: Vec<_> = all[0].root.sections().iter().map(|it| it.id).collect();
    assert_eq!(order, [two, one]);
}

#[test]
fn a_section_that_is_gone_elsewhere_only_loses_its_rows() {
    let (mut server, mut all) = company();
    let id = all[0].act(|it| it.create_section("Klien"));
    let id = id.expect("a free name");
    meet(&mut server, &mut all);
    all[0].act(|it| it.delete_section(id));
    all[0].settle(&mut server);
    all[1].act(|it| it.move_to_section(chat(GENERAL), Some(id)));
    meet(&mut server, &mut all);
    assert_eq!(all[1].reasons(), [RefusalReason::Unavailable]);
    assert!(!all[1].refused[0].is_worth_telling());
}

#[test]
fn rows_of_different_shelves_are_sorted_on_two_devices() {
    let (mut server, mut all) = company();
    let shown = |client: &Client, shelf| {
        let chats = client.root.conversations.iter();
        let mut chats: Vec<_> = chats.filter(|it| client.root.shelf(it) == shelf).collect();
        client.root.sort_rows(shelf, &mut chats);
        chats.iter().map(|it| it.id.0).collect::<Vec<_>>()
    };
    all[0].act(|it| it.join_channel(chat(LUNCH)));
    meet(&mut server, &mut all);
    let channels = Shelf::Channels;
    assert_eq!(shown(&all[0], channels), [GENERAL, MONEY, LUNCH]);
    all[1].act(|it| it.set_starred(chat(GENERAL), true));
    meet(&mut server, &mut all);
    assert!(all[0].act(|it| {
        let spot = RowSpot::Before(chat(MONEY));
        it.place_row(chat(LUNCH), channels, spot)
    }));
    let spot = RowSpot::Before(chat(GENERAL));
    all[1].act(|it| it.place_row(chat(MONEY), Shelf::Starred, spot));
    meet(&mut server, &mut all);
    assert_eq!(shown(&all[1], Shelf::Starred), [MONEY, GENERAL]);
    all[1].act(|it| it.set_starred(chat(MONEY), false));
    meet(&mut server, &mut all);
    assert_eq!(shown(&all[0], Shelf::Starred), [GENERAL]);
    assert_eq!(shown(&all[0], channels), shown(&all[1], channels));
}

#[test]
fn views_go_to_all_devices_and_come_back() {
    let (mut server, mut all) = company();
    let board = ViewSetup {
        layout: Layout::Board,
        ..ViewSetup::first(Scope::Mine)
    };
    let ids: Vec<_> = (0..2)
        .map(|ix| {
            let made = all[ix].act(|it| it.save_view(Scope::Mine, "Pagi", &board));
            made.expect("a free name here")
        })
        .collect();
    meet(&mut server, &mut all);
    let names = all[0].root.views(Scope::Mine).map(|it| &*it.name);
    let mut names: Vec<_> = names.collect();
    names.sort_unstable();
    assert_eq!(names, ["Pagi", "Pagi 2"]);
    let first = ViewSetup::first(Scope::Mine);
    let changed = all[0].act(|it| it.update_view(ids[0], &first));
    let gone = all[1].act(|it| it.delete_view(ids[1])).expect("it");
    meet(&mut server, &mut all);
    assert_eq!(all[0].root.views(Scope::Mine).count(), 1);
    assert!(all[1].act(|it| it.undo_setup(gone)));
    assert!(all[0].act(|it| it.undo_setup(changed.expect("changed"))));
    meet(&mut server, &mut all);
    assert_eq!(all[0].root.views(Scope::Mine).count(), 2);
    let back = all[1].root.view(ids[0]).expect("it is there");
    assert_eq!(back.setup.layout, Layout::Board);
    assert_eq!(all[2].root.views(Scope::Mine).count(), 0);
}
