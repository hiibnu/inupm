//! Copying a report of a project.

use gpui_kit::{Context, Window, component::WindowExt};
use inupm_domain::{MemberId, ProjectId};
use inupm_protocol::ProjectUpdates;
use inupm_tasks::{LastUpdate, project_report};
use inupm_ui::{copy_words, notice, text};

use super::Shell;
use crate::remote::{self, Failure};

/// Identifies the notification about it.
struct ReportCopied;

impl Shell {
    /// Only the server knows what people last said about the project, so it is
    /// asked first.
    pub(super) fn copy_project_report(
        &mut self,
        id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let of = data.id();
        let remote = remote::current(cx).filter(|_| data.sees_project_updates(id));
        let Some(remote) = remote else {
            self.take_report(id, Ok(ProjectUpdates::default()), window, cx);
            return;
        };
        let asked = remote.update(cx, |remote, cx| remote.ask_updates((of, id), None, cx));
        cx.spawn_in(window, async move |this, cx| {
            let told = asked.await;
            // An error means that the window closed.
            _ = this.update_in(cx, |this, window, cx| {
                let data = this.workspace.read(cx);
                // Another workspace may be open by now.
                if data.id() != of {
                    return;
                }
                // Access may be gone since the question.
                let may_read = data.sees_project_updates(id);
                let told = if may_read {
                    told
                } else {
                    Ok(ProjectUpdates::default())
                };
                this.take_report(id, told, window, cx);
            });
        })
        .detach();
    }

    fn take_report(
        &self,
        id: ProjectId,
        told: Result<ProjectUpdates, Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let words = if told.is_ok() {
            "project_report.copied"
        } else {
            "project_report.copied_without"
        };
        let told = told.unwrap_or_default();
        let last = told.updates.first().map(|it| LastUpdate {
            by: MemberId::from(it.by),
            at: data.moment_of(it.at),
            note: &it.note,
        });
        let Some(report) = project_report(data, id, last) else {
            return;
        };
        copy_words(report, cx);
        let done = notice(move || text(words)).id::<ReportCopied>();
        window.push_notification(done.autohide(true), cx);
    }
}
