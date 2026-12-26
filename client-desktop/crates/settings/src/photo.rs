//! Choosing a photo: from a file or a dropped one, then its place in a square.

use std::{cell::Cell, path::PathBuf, sync::Arc};

use gpui_kit::{
    App, AppContext, Bounds, Context, Corners, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, PathPromptOptions, Pixels, Point, Render, RenderImage, Role,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, Window,
    assets::IconName as AppIcon,
    canvas,
    component::{
        ActiveTheme, Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogFooter,
        h_flex,
        slider::{Slider, SliderEvent, SliderState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use inupm_domain::Picture;
use inupm_ui::{
    Crop, PhotoProblem, RoomyDialog, TokenSize, TypeScale, ask_for_paths, files::drop_area,
    focus_ring, read_photo, text,
};

/// The square on screen, in rem.
const STAGE: f32 = 18.;
/// What the dialog needs besides the square, in rem.
const AROUND: f32 = 19.;
/// How far one press of a key moves the picture, as a part of the square.
const STEP: f32 = 0.04;
const FAR_STEP: f32 = 0.2;
/// The zoom counts in percent.
const ZOOM_STEP: f32 = 5.;
const FAR_ZOOM_STEP: f32 = 25.;

/// Someone placed a picture in the square.
pub struct PhotoChosen(pub Picture);

/// The way from a file to a photo.
#[derive(Default)]
pub struct PhotoPicker {
    /// Why the last file cannot be used.
    problem: Option<PhotoProblem>,
    reading: Option<Task<()>>,
    /// The window of the system that was opened last. Whatever began after it
    /// takes its place.
    asking: Option<Task<()>>,
}

impl EventEmitter<PhotoChosen> for PhotoPicker {}

impl PhotoPicker {
    /// Asks for a file with the window of the system.
    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(text("photo.choose")),
        };
        let paths = ask_for_paths(options, cx);
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            // Without an answer the person changed their mind.
            let Some(paths) = paths.await else {
                return;
            };
            // An error means the window closed.
            _ = this.update_in(cx, |this, window, cx| this.read(paths, window, cx));
        }));
    }

    /// Goes on with the first file, or says why it cannot be used.
    fn read(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let renderer = cx.svg_renderer();
        let reading = cx
            .background_executor()
            .spawn(async move { read_photo(&path, &renderer) });
        self.problem = None;
        self.asking = None;
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let image = reading.await;
            // An error means the window closed.
            _ = this.update_in(cx, |this, window, cx| {
                this.reading = None;
                cx.notify();
                match image {
                    Ok(image) => place(image, cx.entity(), window, cx),
                    Err(problem) => this.problem = Some(problem),
                }
            });
        }));
        cx.notify();
    }

    /// What there is to say below the buttons, and whether it is a problem.
    fn note(&self) -> Option<(&'static str, bool)> {
        if self.reading.is_some() {
            return Some(("photo.reading", false));
        }
        let problem = match self.problem? {
            PhotoProblem::Other => "photo.other",
            PhotoProblem::Broken => "photo.broken",
            PhotoProblem::Heavy => "photo.heavy",
            PhotoProblem::Wide => "photo.wide",
        };
        Some((problem, true))
    }

    /// The buttons to change the photo and, if there is one, to remove it.
    /// Below them stands `hint`, or what went wrong.
    pub fn controls(
        this: &Entity<Self>,
        change: &'static str,
        hint: Option<&'static str>,
        remove: Option<Button>,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let picker = this.read(cx);
        let hint = hint.map(|hint| (hint, false));
        let note = picker.note().or(hint).map(|(words, is_problem)| {
            let note = div().id("photo-note").test_support().type_meta();
            if is_problem {
                note.role(Role::Alert).text_color(theme.danger)
            } else {
                note.role(Role::Status).text_color(theme.muted_foreground)
            }
            .aria_label(text(words))
            .child(text(words))
        });
        let choose = this.clone();
        v_flex()
            .gap_1p5()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("change-photo")
                            .outline()
                            .icon(AppIcon::ImagePlus)
                            .label(text(change))
                            .disabled(picker.reading.is_some())
                            .on_click(move |_, window, cx| {
                                choose.update(cx, |picker, cx| picker.choose(window, cx));
                            }),
                    )
                    .children(remove),
            )
            .children(note)
    }

    /// Forgets why the last file cannot be used.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
    }

    /// Takes a picture that is dropped on a surface, which has to be complete.
    pub fn drop_on(this: &Entity<Self>, surface: Div, cx: &App) -> Div {
        let picker = this.clone();
        let read = move |paths, window: &mut Window, cx: &mut App| {
            picker.update(cx, |picker, cx| picker.read(paths, window, cx));
        };
        let words = text("photo.drop");
        drop_area(surface.relative(), words, read, cx)
    }
}

pub fn remove_photo_button() -> Button {
    Button::new("remove-photo")
        .ghost()
        .label(text("photo.remove"))
}

/// A picture behind a square, to be moved and made larger.
struct PhotoPlace {
    image: Arc<RenderImage>,
    crop: Crop,
    zoom: Entity<SliderState>,
    /// Where the pointer was last while it holds the picture.
    held: Option<Point<Pixels>>,
    cutting: Option<Task<()>>,
    picker: Entity<PhotoPicker>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl Focusable for PhotoPlace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Opens the dialog in which someone places a picture in the square.
fn place(
    image: Arc<RenderImage>,
    picker: Entity<PhotoPicker>,
    window: &mut Window,
    cx: &mut Context<PhotoPicker>,
) {
    let view = cx.new(|cx| PhotoPlace::new(image, picker, window, cx));
    let is_new = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if is_new.replace(false) {
            view.focus_handle(cx).focus(window, cx);
        }
        let (enter, click) = (view.clone(), view.clone());
        dialog
            .w(px(440.))
            .roomy(text("photo.place"), view.clone())
            // The dialog closes once the photo is cut out.
            .on_ok(move |_, window, cx| {
                enter.update(cx, |place, cx| place.cut(window, cx));
                false
            })
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel-photo")
                            .ghost()
                            .large()
                            .label(text("chat.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("use-photo")
                            .primary()
                            .large()
                            .label(text("photo.use"))
                            .on_click(move |_, window, cx| {
                                click.update(cx, |place, cx| place.cut(window, cx));
                            }),
                    ),
            )
    });
}

impl PhotoPlace {
    fn new(
        image: Arc<RenderImage>,
        picker: Entity<PhotoPicker>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let zoom = cx.new(|_| {
            SliderState::new()
                .min(100.)
                .max(100. * Crop::MOST_ZOOM)
                .step(ZOOM_STEP)
                .default_value(100.)
        });
        let subscriptions = [
            cx.subscribe_in(&zoom, window, |this, _, event, _, cx| {
                if let SliderEvent::Change(value) = event {
                    this.crop.set_zoom(value.end() / 100.);
                    cx.notify();
                }
            }),
            // It is large, and nothing else would take it out of memory.
            cx.on_release(|this, cx| cx.drop_image(this.image.clone(), None)),
        ];
        Self {
            crop: Crop::new(&image),
            image,
            zoom,
            held: None,
            cutting: None,
            picker,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Makes the photo, tells about it, and closes the dialog.
    fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cutting.is_some() {
            return;
        }
        let (image, crop) = (self.image.clone(), self.crop);
        let cutting = cx
            .background_executor()
            .spawn(async move { crop.cut(&image) });
        self.cutting = Some(cx.spawn_in(window, async move |this, cx| {
            let photo = cutting.await;
            // An error means that the dialog was closed meanwhile.
            _ = this.update_in(cx, |this, window, cx| {
                this.picker.update(cx, |picker, cx| {
                    if let Some(photo) = photo {
                        cx.emit(PhotoChosen(photo));
                    } else {
                        picker.problem = Some(PhotoProblem::Broken);
                        cx.notify();
                    }
                });
                window.close_dialog(cx);
            });
        }));
    }

    fn drag(&mut self, right: f32, down: f32, cx: &mut Context<Self>) {
        self.crop.drag(right, down);
        cx.notify();
    }

    fn zoom_by(&mut self, percent: f32, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.zoom.read(cx).value().end() + percent;
        let value = value.clamp(100., 100. * Crop::MOST_ZOOM);
        self.zoom
            .update(cx, |zoom, cx| zoom.set_value(value, window, cx));
        self.crop.set_zoom(value / 100.);
        cx.notify();
    }

    /// Plus and minus work wherever the keyboard is in the dialog.
    fn zoom_with(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = event.keystroke.modifiers;
        if keys.platform || keys.control || keys.alt {
            return;
        }
        let step = if keys.shift && event.keystroke.key != "=" {
            FAR_ZOOM_STEP
        } else {
            ZOOM_STEP
        };
        match event.keystroke.key.as_str() {
            // With and without the shift key.
            "+" | "=" => self.zoom_by(step, window, cx),
            "-" | "_" => self.zoom_by(-step, window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn move_with(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keys = event.keystroke.modifiers;
        if keys.platform || keys.control || keys.alt {
            return;
        }
        let step = if keys.shift { FAR_STEP } else { STEP };
        match event.keystroke.key.as_str() {
            "left" => self.drag(-step, 0., cx),
            "right" => self.drag(step, 0., cx),
            "up" => self.drag(0., -step, cx),
            "down" => self.drag(0., step, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn render_stage(&self, side: Pixels, cx: &Context<Self>) -> impl IntoElement + use<> {
        let corner = side * TokenSize::ROUNDNESS;
        let (image, crop) = (self.image.clone(), self.crop);
        let (view, is_held) = (cx.weak_entity(), self.held.is_some());
        let picture = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                paint(image, &crop, bounds, corner, window);
                if !is_held {
                    return;
                }
                // The pointer may leave the square, and still holds the picture.
                window.on_mouse_event({
                    let view = view.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.bubble() {
                            // An error means the dialog closed.
                            _ = view.update(cx, |this, cx| this.pull(event, bounds, cx));
                        }
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    _ = view.update(cx, Self::let_go);
                });
            },
        );
        div()
            .id("photo-stage")
            .test_support()
            .role(Role::Image)
            .aria_label(text("photo.stage"))
            .track_focus(&self.focus)
            .tab_index(0)
            .relative()
            .flex_none()
            .size(side)
            .rounded(corner)
            .focus_visible(|style| focus_ring(style, cx))
            .map(|stage| {
                if is_held {
                    stage.cursor_grabbing()
                } else {
                    stage.cursor_grab()
                }
            })
            .on_key_down(cx.listener(Self::move_with))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.held = Some(event.position);
                    cx.notify();
                }),
            )
            .child(picture.size_full())
            // A picture can have the colour of the dialog.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(corner)
                    .border_1()
                    .border_color(cx.theme().border),
            )
    }

    fn pull(&mut self, event: &MouseMoveEvent, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let Some(last) = self.held else {
            return;
        };
        // It was let go where nobody could tell, such as in another window.
        if event.pressed_button != Some(MouseButton::Left) {
            self.let_go(cx);
            return;
        }
        self.held = Some(event.position);
        let by = event.position - last;
        self.drag(by.x / bounds.size.width, by.y / bounds.size.height, cx);
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.held = None;
        cx.notify();
    }
}

fn paint(
    image: Arc<RenderImage>,
    crop: &Crop,
    bounds: Bounds<Pixels>,
    corner: Pixels,
    window: &mut Window,
) {
    let whole = crop.picture_bounds(bounds);
    let painted = window.paint_image(bounds, whole, Corners::all(corner), image, 0, false);
    if let Err(error) = painted {
        eprintln!("a picture could not be painted: {error}");
    }
}

impl Render for PhotoPlace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rem = window.rem_size();
        // A low window keeps the buttons in sight.
        let room = window.viewport_size().height - rem * AROUND;
        let side = (rem * STAGE).min(room).max(rem * 8.);
        let muted = cx.theme().muted_foreground;
        v_flex()
            .on_key_down(cx.listener(Self::zoom_with))
            .gap_4()
            .child(
                div()
                    .type_meta()
                    .text_color(muted)
                    .child(text("photo.place_hint")),
            )
            .child(h_flex().justify_center().child(self.render_stage(side, cx)))
            .child(
                h_flex()
                    .gap_4()
                    .child(div().flex_none().type_row().child(text("photo.zoom")))
                    .child(Slider::new(&self.zoom).accessibility_label(text("photo.zoom"))),
            )
    }
}
