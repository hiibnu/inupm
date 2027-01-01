//! The rooms that planned meetings take: those that a company set up on a server,
//! or else those of the office.

use std::sync::Arc;

use inupm_protocol::{Capability, limits};

use crate::{
    MeetingId, MeetingPlan, Moment, NameProblem, Permission, RoomId, RoomKind, Workspace,
    codec::stored, setup::check_free_name,
};

/// A room of a workspace on a server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingRoom {
    pub id: RoomId,
    pub name: Arc<str>,
    /// Also by meetings that the current member cannot see.
    pub(crate) taken: Vec<Booking>,
    pub(crate) is_deleted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Booking {
    pub meeting: MeetingId,
    pub at: Moment,
    pub minutes: u32,
}

impl Booking {
    fn overlaps(&self, plan: &MeetingPlan) -> bool {
        self.at < plan.end() && plan.at < self.at.plus_minutes(self.minutes)
    }
}

impl Workspace {
    /// Whether the company sets up its rooms itself. Without a server they are
    /// those of the office.
    pub fn has_own_rooms(&self) -> bool {
        self.is_on_server() && self.offers(Capability::MeetingRooms)
    }

    /// Every room that was set up, by name.
    pub fn own_rooms(&self) -> Vec<&MeetingRoom> {
        let mut rooms: Vec<_> = self.rooms.iter().filter(|it| !it.is_deleted).collect();
        rooms.sort_by_cached_key(|it| it.name.to_lowercase());
        rooms
    }

    pub fn own_room(&self, id: RoomId) -> Option<&MeetingRoom> {
        self.rooms.iter().find(|it| it.id == id && !it.is_deleted)
    }

    /// Every room that a meeting can take, with its name.
    pub fn bookable_rooms(&self) -> Vec<(RoomId, Arc<str>)> {
        if self.has_own_rooms() {
            let rooms = self.own_rooms().into_iter();
            return rooms.map(|it| (it.id, it.name.clone())).collect();
        }
        let rooms = self.floor.rooms.iter();
        let has_office = self.offers(Capability::Office);
        let rooms = rooms.filter(|it| has_office && it.kind == RoomKind::Meeting);
        rooms.map(|it| (it.id, it.name.clone())).collect()
    }

    /// Whether a meeting that the current member cannot see has a room then.
    /// What is on the screen is newer than what the room tells of it.
    pub(crate) fn is_taken_unseen(
        &self,
        room: RoomId,
        plan: &MeetingPlan,
        except: Option<MeetingId>,
    ) -> bool {
        self.own_room(room).is_some_and(|it| {
            it.taken.iter().any(|it| {
                Some(it.meeting) != except
                    && it.overlaps(plan)
                    && self.any_meeting(it.meeting).is_none()
            })
        })
    }

    pub fn can_manage_rooms(&self) -> bool {
        self.has_own_rooms() && self.may(Permission::ManageRooms)
    }

    /// The name that a room would get. `own` may keep its own.
    pub fn check_room_name(&self, typed: &str, own: Option<RoomId>) -> Result<String, NameProblem> {
        if !self.can_manage_rooms() {
            return Err(NameProblem::NotAllowed);
        }
        // No database can hold the character zero.
        let typed = typed.replace('\0', "");
        let others = self.rooms.iter();
        let others = others.filter(|it| !it.is_deleted && Some(it.id) != own);
        check_free_name(
            &typed,
            limits::MEETING_ROOM_NAME,
            others.map(|it| &*it.name),
        )
    }

    pub fn create_room(&mut self, name: &str) -> Result<RoomId, NameProblem> {
        let name = self.check_room_name(name, None)?;
        let id = self.mint_id().ok_or(NameProblem::NotAllowed)?;
        self.rooms.push(MeetingRoom {
            id: RoomId(id),
            name: name.into(),
            taken: Vec::new(),
            is_deleted: false,
        });
        Ok(RoomId(id))
    }

    pub fn rename_room(&mut self, id: RoomId, name: &str) -> Result<(), NameProblem> {
        let name = self.check_room_name(name, Some(id))?;
        let mut rooms = self.rooms.iter_mut();
        if let Some(room) = rooms.find(|it| it.id == id && !it.is_deleted) {
            room.name = name.into();
        }
        Ok(())
    }

    /// Its meetings go on without one, unless it returns.
    pub fn delete_room(&mut self, id: RoomId) -> bool {
        let can = self.can_manage_rooms();
        let room = self.rooms.iter_mut().find(|it| it.id == id);
        room.is_some_and(|room| can && !std::mem::replace(&mut room.is_deleted, true))
    }

    /// Takes back [`Self::delete_room`], unless another room has the name by now.
    pub fn restore_room(&mut self, id: RoomId) -> bool {
        let Some(ix) = self.rooms.iter().position(|it| it.id == id) else {
            return false;
        };
        let name = self.rooms[ix].name.clone();
        let can = self.check_room_name(&name, Some(id)).is_ok();
        can && std::mem::replace(&mut self.rooms[ix].is_deleted, false)
    }
}

stored! {
    struct MeetingRoom { id, name, taken, is_deleted }
}

stored! {
    struct Booking { meeting, at, minutes } if (|it| it.minutes <= limits::MEETING_MINUTES)
}
