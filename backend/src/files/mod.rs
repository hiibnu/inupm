//! Files: how their bytes come and go, and which messages hold them.
//! Those of tasks are in `tasks::files`.

mod attach;
mod cleaning;
mod depot;
mod downloads;
mod picture;
mod uploads;

use inupm_protocol::{File, PictureSize};
use sqlx::FromRow;

use crate::{Result, api::Reader, shares::Shares};

pub use attach::{
    Attached, attach, check, is_list, keep_waiting, of_messages, of_waiting, passed_on, waiting,
};
pub use cleaning::{clean, count_strangers};
pub use depot::Depot;
pub use downloads::download;
pub use uploads::{Part, begin, cancel, put_part, state};

/// Parts that one person may send at the same time, in all their workspaces.
const PARTS: usize = 4;
/// The same for everyone together. Each one is in memory until it is written.
const ALL_PARTS: usize = 16;
/// Files that one member may read at the same time.
const DOWNLOADS: usize = 8;

/// Who is moving bytes right now.
pub struct Traffic {
    /// By account.
    parts: Shares<i64>,
    all_parts: Shares<()>,
    downloads: Shares<Reader>,
}

impl Default for Traffic {
    fn default() -> Self {
        Self {
            parts: Shares::new(PARTS),
            all_parts: Shares::new(ALL_PARTS),
            downloads: Shares::new(DOWNLOADS),
        }
    }
}

/// What a record says about a file.
#[derive(FromRow)]
pub struct FileRow {
    id: i64,
    name: String,
    size: i64,
    width: Option<i32>,
    height: Option<i32>,
}

impl TryFrom<FileRow> for File {
    type Error = crate::Error;

    fn try_from(row: FileRow) -> Result<Self> {
        let picture = match (row.width, row.height) {
            (Some(width), Some(height)) => Some(PictureSize {
                width: width.try_into()?,
                height: height.try_into()?,
            }),
            _ => None,
        };
        Ok(Self {
            id: row.id.try_into()?,
            name: row.name,
            size: row.size.try_into()?,
            picture,
        })
    }
}
