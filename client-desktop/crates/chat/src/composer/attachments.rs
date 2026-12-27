//! The files that go with a text: choosing, dropping, and pasting them, and how
//! they stand above the buttons until they are sent.

use std::path::PathBuf;

use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::input::Paste,
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        live_region::LiveRegion,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Attachment, Capability, DraftPlace, FileId, FilePlace, FileProblem};
use inupm_ui::{
    TypeScale,
    files::{
        Clip, FileThumb, Picked, attach_label, choose_files, clipped, is_shown, problem_words,
        read_later, size_label,
    },
    text, text_with,
};

use super::{Composer, ComposerEvent};
use crate::AttachFiles;

/// More sentences than these say less.
const TOLD: usize = 2;

impl Composer {
    /// Where files wait with the text. A change to a message takes none.
    fn file_place(&self) -> Option<DraftPlace> {
        let kept = self.kept.as_ref().filter(|_| !self.is_edit())?;
        Some(kept.place)
    }

    /// Where a new file would go, if the workspace takes any.
    fn new_file_place(&self, cx: &gpui_kit::App) -> Option<DraftPlace> {
        let data = self.workspace.read(cx);
        self.file_place().filter(|place| {
            let is_on_task = matches!(place, DraftPlace::Task(_));
            data.offers(Capability::Files) && (!is_on_task || data.offers(Capability::TaskFiles))
        })
    }

    pub(super) fn takes_files(&self, cx: &gpui_kit::App) -> bool {
        self.new_file_place(cx).is_some()
    }

    /// The files that stand in the draft.
    pub fn files<'a>(&self, cx: &'a gpui_kit::App) -> &'a [Attachment] {
        let draft = self.file_place();
        let draft = draft.and_then(|place| self.workspace.read(cx).draft(place));
        draft.map_or(&[], |draft| &draft.files)
    }

    /// Asks the system for files.
    pub fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(place) = self.new_file_place(cx) {
            choose_files(window, cx, Self::adder(place));
        }
    }

    /// Attaches files from the disk, for example dropped ones.
    pub fn attach_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(place) = self.new_file_place(cx) {
            read_later(paths, window, cx, Self::adder(place));
        }
    }

    pub(super) fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.new_file_place(cx) else {
            return;
        };
        match clipped(cx) {
            Some(Clip::Paths(paths)) => read_later(paths, window, cx, Self::adder(place)),
            Some(Clip::Picture(image)) => {
                let picked = Picked::pasted(&image, self.workspace.read(cx));
                self.add_picked(place, picked, window, cx);
            }
            // The field pastes text by itself.
            None => return,
        }
        cx.stop_propagation();
    }

    /// Files take a moment to read. They belong to the draft they were chosen
    /// for, whatever is on screen by then.
    fn adder(
        place: DraftPlace,
    ) -> impl FnOnce(&mut Self, Picked, &mut Window, &mut Context<Self>) + 'static {
        move |this, picked, window, cx| this.add_picked(place, picked, window, cx)
    }

    fn add_picked(
        &mut self,
        place: DraftPlace,
        picked: Picked,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Picked { files, problems } = picked;
        let names: Vec<_> = files.iter().map(|file| file.name.clone()).collect();
        // The words that were typed last belong to the draft too.
        self.keep(cx);
        let taken = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.attach(place, files)
        });
        if self.file_place() != Some(place) {
            return;
        }
        let left = names.iter().skip(taken);
        let left = left.map(|name| (SharedString::from(name), FileProblem::TooMany));
        let problems: Vec<_> = problems.into_iter().chain(left).collect();
        self.problems = problems
            .iter()
            .take(TOLD)
            .map(|(name, problem)| problem_words(name, *problem))
            .collect();
        if problems.len() > TOLD {
            let more = (problems.len() - TOLD).to_string();
            self.problems
                .push(text_with("files.more_problems", "count", &more));
        }
        self.focus(window, cx);
        cx.notify();
    }

    fn detach(&mut self, id: FileId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.file_place() else {
            return;
        };
        self.workspace.update(cx, |data, cx| {
            data.remove_file(FilePlace::Draft(place), id);
            cx.notify();
        });
        self.problems.clear();
        // The button that was pressed is gone.
        self.focus(window, cx);
        cx.notify();
    }

    pub(super) fn attach_button(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        self.new_file_place(cx).map(|_| {
            Button::new("attach-files")
                .ghost()
                .icon(AppIcon::Paperclip)
                .size(rems(2.25))
                .accessibility_label(attach_label())
                .tooltip_with_action(attach_label(), &AttachFiles, Some("Writing"))
                .on_click(cx.listener(|this, _, window, cx| this.choose_files(window, cx)))
        })
    }

    pub(super) fn render_files(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let files = self.files(cx);
        let chips: Vec<_> = files
            .iter()
            .map(|file| self.render_file(file, cx))
            .collect();
        (!chips.is_empty()).then(|| {
            h_flex()
                .id("draft-files")
                .test_support()
                .flex_wrap()
                .gap_2()
                .px_1()
                .py_1()
                // Ten files must not cover the conversation.
                .max_h(rems(9.))
                .overflow_y_scroll()
                .children(chips)
        })
    }

    fn render_file(&self, file: &Attachment, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (id, ring) = (file.id, theme.ring);
        let name = SharedString::from(&file.name);
        let label = text_with("files.remove_named", "name", &name);
        let place = self.file_place().map(FilePlace::Draft);
        let place = place.filter(|_| is_shown(file));
        let thumb = div()
            .id(("draft-picture", id.0))
            .test_support()
            .flex_none()
            .rounded(rems(0.75))
            .border_1()
            .border_color(theme.transparent)
            .child(FileThumb::new(file, 2.25))
            .when_some(place, |thumb, place| {
                thumb
                    .role(gpui_kit::Role::Button)
                    .aria_label(name.clone())
                    .focusable()
                    .tab_index(0)
                    .cursor_pointer()
                    .focus_visible(|style| style.border_color(ring))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ComposerEvent::ShowPicture(place, id));
                    }))
            });
        h_flex()
            .id(("draft-file", id.0))
            .test_support()
            .flex_none()
            .max_w_full()
            .h(rems(3.))
            .pl(rems(0.3125))
            .pr_1()
            .gap_2p5()
            .rounded(rems(0.875))
            .bg(theme.muted)
            .child(thumb)
            .child(
                v_flex()
                    .min_w_0()
                    .max_w(rems(10.))
                    .child(div().type_meta().truncate().child(name))
                    .child(
                        div()
                            .type_micro()
                            .tabular()
                            .text_color(theme.muted_foreground)
                            .child(size_label(file.size)),
                    ),
            )
            .child(
                Button::new(("detach-file", id.0))
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .accessibility_label(label.clone())
                    .tooltip(label)
                    .on_click(cx.listener(move |this, _, window, cx| this.detach(id, window, cx))),
            )
    }

    pub(super) fn render_problems(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let words = self.problems.join(" ");
        (!words.is_empty()).then(|| {
            h_flex()
                .id("file-problems")
                .test_support()
                .aria_label(words.clone())
                .mx_1()
                .mt_1()
                .pl_3()
                .pr_1p5()
                .py_1p5()
                .gap_2p5()
                .rounded(rems(0.75))
                .bg(cx.theme().muted)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .type_meta()
                        .child(LiveRegion::new("file-problem-words", words)),
                )
                .child(
                    Button::new("dismiss-problems")
                        .ghost()
                        .small()
                        .icon(IconName::Close)
                        .accessibility_label(text("files.dismiss"))
                        .tooltip(text("files.dismiss"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.problems.clear();
                            this.focus(window, cx);
                            cx.notify();
                        })),
                )
        })
    }
}
