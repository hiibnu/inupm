use gpui_kit::{
    InteractiveElement, IntoElement, ParentElement, SharedString, Styled, TestSupportExt,
    component::dialog::Dialog, div, rems,
};

/// A dialog whose content does not crowd its edges, its title, or its buttons.
pub trait RoomyDialog {
    #[must_use]
    fn roomy(self, title: impl Into<SharedString>, content: impl IntoElement) -> Self;
}

impl RoomyDialog for Dialog {
    fn roomy(self, title: impl Into<SharedString>, content: impl IntoElement) -> Self {
        self.p(rems(1.25)).title(title.into()).child(
            div()
                .id("dialog-content")
                .test_support()
                .w_full()
                .mt_1p5()
                .child(content),
        )
    }
}
