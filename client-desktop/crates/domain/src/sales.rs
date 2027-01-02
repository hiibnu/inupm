//! Who sees the deals of a company. The deals themselves never come in here,
//! because a workspace is written to the disk.

use inupm_protocol::Capability;

use crate::{Access, Permission, Workspace};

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
