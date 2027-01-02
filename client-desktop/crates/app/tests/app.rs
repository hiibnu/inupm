//! All tests of the real interface in one program. Each program holds a WebRTC of its
//! own, and linking one for every file took Windows most of an hour. A new file is named
//! here. `cargo test -p inupm --test app news::` runs those of one file.

#![allow(
    clippy::duplicate_mod,
    reason = "every file adds its own steps to the `TestApp` of `common`"
)]

mod accounts;
mod approvals;
mod automation;
mod calendar;
mod calls;
mod channels;
mod conversations;
mod docs;
mod drafts;
mod files;
mod goals;
mod keep;
mod layout;
mod meetings;
mod messages;
mod news;
mod outside;
mod overview;
mod photo;
mod projects;
mod returning;
mod returning_edges;
mod returning_pages;
mod returning_panels;
mod review_calls;
mod review_chat;
mod review_cross;
mod review_design;
mod review_proj;
mod review_rules;
mod review_saving;
mod review_shell;
mod review_speed;
mod review_trial;
mod saving;
mod sidebar;
mod sign_in;
mod slash;
mod talk;
mod task_entries;
mod task_parts;
mod task_plans;
mod task_relations;
mod task_views;
mod timeline;
mod ui;
mod updates;
