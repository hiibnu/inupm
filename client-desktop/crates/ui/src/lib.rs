//! The product's visual language: theme, tokens, type scale, and the small
//! elements shared by chat, tasks, and the office.

mod actor;
mod approval;
mod attention;
mod character;
mod choose;
mod chosen;
mod color;
mod command_key;
mod conversation;
mod depth;
mod dialog;
mod doc;
mod elevation;
mod emoji;
mod exact_list;
mod field;
pub mod files;
mod found;
mod goal;
mod google;
mod i18n;
mod message_words;
mod moving;
mod person;
mod photo;
mod preferences;
mod profile;
mod reaction;
mod scheme;
mod side_tabs;
mod sight;
mod status;
mod switch;
mod system;
mod talk;
mod theme;
mod tile;
mod to_come;
mod tokens;
mod tools;
mod typography;

rust_i18n::i18n!("../../locales", fallback = "en");

pub use actor::{Actor, ActorToken, actor_name, robot_tint, service_icon};
pub use approval::{
    approval_detail, approval_icon, approval_kind_label, approval_state_label, approval_tint,
    leave_days_label, rupiah_label, work_days_label,
};
pub use attention::{Hearing, attention_button, attention_label, attention_menu};
pub use character::{
    FIGURE_FEET, FIGURE_HEIGHT, FIGURE_WIDTH, Facing, LookColors, Step, figure_svg, look_colors,
    portrait_svg,
};
pub use choose::{Choices, FILTER_VALUE, choose, filter_button, people, people_in};
pub use chosen::{Chosen, code_of, value_of};
pub use color::{color, to_hex};
pub use command_key::COMMAND_KEY;
pub use conversation::{conversation_tile, member_count};
pub use depth::Depth;
pub use dialog::RoomyDialog;
pub use doc::{DOC_ROW, doc_changed_label, doc_home_label, doc_label, doc_row, doc_title};
pub use elevation::Elevation;
pub use emoji::{
    EmojiGlyph, PictureGlyph, can_draw, emoji_for_others, emoji_label, emoji_picture, emoji_text,
    paint_picture,
};
pub use exact_list::{ExactList, exact_list, recount_list, start_list_at};
pub use field::{StartRing, focus_ring, notice, soft_input, undo_button};
pub use found::{found_style, found_text};
pub use goal::{
    ProgressLine, goal_status_icon, goal_status_label, goal_status_mark, goal_status_tint,
    quarter_label, result_label,
};
pub use google::GoogleMark;
pub use i18n::{
    Locale, date_label, days_label, decimal_mark, due_date_label, due_label, full_date_label,
    length_label, moment_label, month_label, plan_label, plan_title, presence_label,
    priority_label, short_month, status_label, text, text_count, text_with, text_with_all,
    until_label, when_label,
};
pub use message_words::message_words;
pub use person::{
    AvatarStack, Figure, PersonToken, PresenceDot, TokenSize, paint_presence, paint_quiet,
};
pub use photo::{Crop, PhotoProblem, read_photo};
pub use preferences::{
    Answers, Appearance, Chime, Clock, Motion, News, Preferences, Scheme, Setting, Start, TextSize,
};
pub use profile::{
    Reach, ShowPerson, availability_label, end_label, person_link, resting_line, show_person,
    typing_line, zone_label,
};
pub use reaction::{ReactionGlyph, reaction_label};
pub use scheme::{Seeds, Swatch};
pub use side_tabs::{side_tab, side_tabs};
pub use sight::{Marks, Returns, Sight, id_of_words, list_sight, return_list};
pub use status::{StatusGlyph, stage_label, stage_tint, status_tint, task_status_label};
pub use switch::switch_option;
pub use system::{ask_for_new_path, ask_for_paths, copied_words, copy_words};
pub use talk::Talk;
pub use theme::{follow_system, init};
pub use tile::IconTile;
pub use to_come::{more_button, rest_to_come_line, to_come, to_come_line};
pub use tokens::{AppTokens, Tint, app_tokens};
pub use tools::Tools;
pub use typography::TypeScale;
