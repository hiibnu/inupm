//! The files that stand on a task, and those that go with its comments.

use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement,
    Styled, TestSupportExt, Window,
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
};
use inupm_domain::{Comment, FileId, FilePlace, Task, Workspace};
use inupm_ui::{
    TypeScale,
    files::{
        FileCard, FileGroup, FileThumb, Picked, choose_files, is_shown, open_file, problem_words,
    },
    text, when_label,
};

use super::{TaskPanel, heading};

impl TaskPanel {
    /// Shows a picture large.
    pub(super) fn show_picture(
        &self,
        place: FilePlace,
        file: FileId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.shell.clone();
        // The shell reads this panel, so this update ends first.
        window.defer(cx, move |window, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| shell.show_picture(place, file, window, cx));
        });
    }

    fn choose_files(window: &mut Window, cx: &mut Context<Self>) {
        choose_files(window, cx, |this: &mut Self, picked, _, cx| {
            let Picked { files, problems } = picked;
            this.file_problems = problems
                .iter()
                .map(|(name, problem)| problem_words(name, *problem))
                .collect();
            this.edit(cx, |data, task| data.attach_to_task(task, files));
            cx.notify();
        });
    }

    pub(super) fn render_files(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let is_fixed = self.is_fixed(cx);
        if is_fixed && task.files.is_empty() {
            return None;
        }
        let place = FilePlace::Task(task.id);
        let view = cx.weak_entity();
        let cards = task.files.iter().map(|added| {
            let by = data.member(added.by).map_or("", |by| by.first_name());
            let at = when_label(added.at, data.now());
            let (file, view) = (added.file.clone(), view.clone());
            FileCard::new(&added.file)
                .detail(format!("{by}, {at}"))
                .preview(FileThumb::new(&added.file, 2.5))
                .menu(&self.workspace, place)
                .on_open(move |id, window, cx| {
                    if is_shown(&file) {
                        // An error means the panel closed.
                        _ = view.update(cx, |this, cx| this.show_picture(place, id, window, cx));
                    } else {
                        open_file(&file, window, cx);
                    }
                })
        });
        let cards: Vec<_> = cards.collect();
        let has_files = !cards.is_empty();
        let muted = cx.theme().muted_foreground;
        let problems = self.file_problems.join(" ");
        let section = v_flex()
            .id("task-files")
            .test_support()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .child(heading(text("files.title")))
                    .children((!is_fixed).then(|| {
                        Button::new("add-task-files")
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .accessibility_label(text("files.attach"))
                            .tooltip(text("files.attach"))
                            .on_click(cx.listener(|_, _, window, cx| {
                                Self::choose_files(window, cx);
                            }))
                    })),
            )
            .children(cards)
            .when(!has_files, |section| {
                section.child(
                    div()
                        .type_row()
                        .text_color(muted)
                        .child(text("files.none_on_task")),
                )
            })
            .when(!problems.is_empty(), |section| {
                section.child(
                    div()
                        .id("task-file-problems")
                        .test_support()
                        .role(Role::Status)
                        .aria_label(problems.clone())
                        .type_meta()
                        .text_color(muted)
                        .child(problems),
                )
            });
        Some(section)
    }

    /// What a comment brings along.
    pub(super) fn comment_files(
        &self,
        comment: &Comment,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        (!comment.files.is_empty()).then(|| {
            let view = cx.weak_entity();
            let place = FilePlace::Comment(self.task, comment.id);
            let group = FileGroup::new(
                &self.workspace,
                place,
                &comment.files,
                move |place, file, window, cx| {
                    // An error means the panel closed.
                    _ = view.update(cx, |this, cx| this.show_picture(place, file, window, cx));
                },
            );
            div().pt_1().child(group)
        })
    }
}
