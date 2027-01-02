//! Who sees the deals of a company. The deals themselves never come in here,
//! because a workspace is written to the disk.

use inupm_protocol::{Capability, Day};

use crate::{
    Access, Permission, Workspace,
    sync::convert::{day, wire_day},
};

/// The day by which a deal should be won, as the calendar here counts.
pub fn deal_due(of: Day) -> u32 {
    day(of)
}

/// Nothing if it is beyond the calendar of the server.
pub fn deal_due_on_wire(day: u32) -> Option<Day> {
    wire_day(day)
}

impl Workspace {
    /// Managers do, and whom they chose. Only a server has any.
    pub fn sees_sales(&self) -> bool {
        let is_chosen = self.member(self.me).is_some_and(|it| it.sees_sales);
        let access = self.access();
        self.is_on_server()
            && self.offers(Capability::Sales)
            && (access.may(Permission::ManageMembers) || is_chosen && access != Access::Guest)
    }
}
