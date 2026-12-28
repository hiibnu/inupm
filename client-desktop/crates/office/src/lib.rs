//! The virtual office. `world` holds movement, collision, and encounters
//! without any UI types; `view` shows it as a map or as a list.

mod art;
mod controls;
mod list;
mod minimap;
mod paint;
mod path;
mod props;
mod sprites;
mod together;
mod view;
mod world;

use gpui_kit::{App, KeyBinding, actions};
use inupm_ui::cmd;

pub use list::{door_icon, entry_action};
pub use paint::{NAME_PLATE, Target};
pub use view::{Layout, OfficeEvent, OfficeView};
pub use world::{Actor, ActorId, Direction, Entry, World};

actions!(
    office,
    [
        GoToDesk,
        KnockNearby,
        ToggleLayout,
        ToggleMinimap,
        WaveNearby,
        ZoomIn,
        ZoomOut
    ]
);

pub fn init(cx: &mut App) {
    let context = Some("Office");
    cx.bind_keys([
        KeyBinding::new(cmd!("="), ZoomIn, context),
        KeyBinding::new(cmd!("-"), ZoomOut, context),
        KeyBinding::new("h", GoToDesk, context),
        KeyBinding::new("e", WaveNearby, context),
        KeyBinding::new("k", KnockNearby, context),
        KeyBinding::new("m", ToggleMinimap, context),
        KeyBinding::new("l", ToggleLayout, context),
    ]);
}
