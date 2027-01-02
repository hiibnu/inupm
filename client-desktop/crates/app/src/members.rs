//! The people of the workspace: who may do what, who is asked to come, and what
//! was decided about them.

mod audit;
mod invite;
mod page;
mod people;
mod quota;
mod requests;
mod roles;
mod server_audit;

use gpui_kit::SharedString;
use inupm_domain::Access;
use inupm_ui::text;

pub use invite::{invite_problem, open_invite};
pub use page::{MembersView, Side};
pub(crate) use requests::request_words;

pub fn access_label(access: Access) -> SharedString {
    text(match access {
        Access::Owner => "member.owner",
        Access::Admin => "member.admin",
        Access::Member => "member.member",
        Access::Guest => "member.guest",
    })
}
