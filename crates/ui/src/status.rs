use gpui_kit::{
    App, BorderStyle, Bounds, ContentMask, Hsla, IntoElement, PathBuilder, Pixels, RenderOnce,
    SharedString, Styled, Window, canvas, component::ActiveTheme, fill, point, px, quad, rems,
    size, transparent_black,
};
use inupm_domain::{Stage, Task, TaskStatus, Workspace};

use crate::{Tint, app_tokens, status_label};

/// The one symbol for a task's status, shared by every view. Each status has
/// its own shape, so it reads without colour. A status that a project made
/// keeps the shape of its kind.
#[derive(IntoElement)]
pub struct StatusGlyph {
    status: TaskStatus,
    /// The pastel that the project chose.
    color: Option<u64>,
}

impl StatusGlyph {
    pub fn new(status: TaskStatus) -> Self {
        Self {
            status,
            color: None,
        }
    }

    pub fn stage(stage: &Stage) -> Self {
        Self {
            status: stage.kind,
            color: stage.color,
        }
    }

    /// The status of a task in its project.
    pub fn of(task: &Task, data: &Workspace) -> Self {
        let stage = data.stage(task.stage());
        stage.map_or_else(|| Self::new(task.status), Self::stage)
    }
}

/// What a project calls a status.
pub fn stage_label(stage: &Stage) -> SharedString {
    let name = stage.name.as_ref();
    name.map_or_else(|| status_label(stage.kind), SharedString::from)
}

/// What its project calls the status of a task.
pub fn task_status_label(task: &Task, data: &Workspace) -> SharedString {
    let stage = data.stage(task.stage());
    stage.map_or_else(|| status_label(task.status), stage_label)
}

/// The colour pair of a status that a project may have coloured.
pub fn stage_tint(stage: &Stage, cx: &App) -> Tint {
    tint_of(stage.kind, stage.color, cx)
}

fn tint_of(status: TaskStatus, color: Option<u64>, cx: &App) -> Tint {
    color.map_or_else(
        || status_tint(status, cx),
        |color| app_tokens(cx).pastel(color),
    )
}

/// The colour pair of a task's status, for chips and tiles.
pub fn status_tint(status: TaskStatus, cx: &App) -> Tint {
    let theme = cx.theme();
    let ink = match status {
        TaskStatus::NotStarted => theme.muted_foreground,
        TaskStatus::InProgress => theme.link,
        TaskStatus::InReview => theme.warning,
        TaskStatus::Blocked => theme.danger,
        TaskStatus::Done => theme.success,
    };
    Tint {
        fill: ink.opacity(0.12),
        ink,
    }
}

impl RenderOnce for StatusGlyph {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let status = self.status;
        let color = tint_of(status, self.color, cx).ink;
        let cutout = cx.theme().background;
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| paint(status, bounds, color, cutout, window),
        )
        .flex_none()
        .size(rems(1.))
    }
}

fn paint(
    status: TaskStatus,
    bounds: Bounds<Pixels>,
    color: Hsla,
    cutout: Hsla,
    window: &mut Window,
) {
    let unit = bounds.size.width / 14.;
    let radius = bounds.size.width / 2.;
    let disc = |background: Hsla, border: Pixels| {
        quad(
            bounds,
            radius,
            background,
            border,
            color,
            BorderStyle::Solid,
        )
    };
    let bar = |x: f32, y: f32, w: f32, h: f32| {
        Bounds::new(
            bounds.origin + point(unit * x, unit * y),
            size(unit * w, unit * h),
        )
    };

    match status {
        TaskStatus::NotStarted => window.paint_quad(disc(transparent_black(), unit * 1.5)),
        TaskStatus::InProgress => {
            window.paint_quad(disc(transparent_black(), unit * 1.5));
            let left = Bounds::new(bounds.origin, size(radius, bounds.size.height));
            window.with_content_mask(Some(ContentMask { bounds: left }), |window| {
                window.paint_quad(disc(color, px(0.)));
            });
        }
        TaskStatus::InReview => {
            window.paint_quad(disc(transparent_black(), unit * 1.5));
            window.paint_quad(fill(bar(4.75, 4.5, 1.5, 5.), color));
            window.paint_quad(fill(bar(7.75, 4.5, 1.5, 5.), color));
        }
        TaskStatus::Blocked => {
            window.paint_quad(disc(color, px(0.)));
            window.paint_quad(fill(bar(3.5, 6., 7., 2.), cutout));
        }
        TaskStatus::Done => {
            window.paint_quad(disc(color, px(0.)));
            let mut check = PathBuilder::stroke(unit * 1.6);
            check.move_to(bounds.origin + point(unit * 4., unit * 7.3));
            check.line_to(bounds.origin + point(unit * 6.2, unit * 9.4));
            check.line_to(bounds.origin + point(unit * 10., unit * 5.));
            if let Ok(path) = check.build() {
                window.paint_path(path, cutout);
            }
        }
    }
}
