//! Files on this computer: choosing them, reading them, showing them, and
//! handing them to the system.

mod access;
mod card;
mod group;
mod picture;
mod row;

pub use access::{
    Clip, Picked, attach_label, choose_files, clipped, copy_picture, drop_area, open_file,
    problem_words, read_later, remove_file, reveal_file,
};
pub use card::{FileCard, file_kind_label, file_menu, file_tile, size_label};
pub use group::{FileGroup, FileThumb, is_shown, picture_body};
pub(crate) use picture::reduced;
pub use picture::{PictureView, Shown, large_picture, picture, picture_size};
pub use row::{FILE_ROW, file_label, file_place_label, file_row};
