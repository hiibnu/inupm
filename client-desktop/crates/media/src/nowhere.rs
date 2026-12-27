//! In place of `room.rs` where calls are not possible yet. See
//! [`Media::CAN_CALL`](crate::Media::CAN_CALL).

use crate::{Devices, End, session::Place};

pub(crate) async fn stay(_: (&str, &str), _: Place) -> End {
    End::Lost
}

pub(crate) fn devices(_is_made: bool) -> Devices {
    Devices::default()
}
