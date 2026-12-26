//! Files on this computer: choosing them, reading them, showing them, and
//! handing them to the system.

mod access;
mod card;
mod group;
mod picture;
mod row;
mod server;

pub use access::{
    Clip, Picked, attach_label, choose_files, clipped, copy_picture, drop_area, open_file,
    problem_words, read_later, remove_file, reveal_file,
};
pub use card::{FileCard, file_kind_label, file_menu, file_tile, size_label};
pub use group::{FileGroup, FileThumb, is_shown, picture_body};
pub use picture::{
    PictureView, Shown, forget_pictures, large_picture, picture, picture_size, retry_picture,
    retry_pictures,
};
pub(crate) use picture::{reduced, small_pixels};
pub use row::{FILE_ROW, file_label, file_place_label, file_row};
pub use server::{Fetched, ServerFiles, download_file, set_server_files};
