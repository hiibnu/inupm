//! Scripted performance run, built only with the `perf` feature. It scrolls a
//! long conversation, scrolls 5,000 tasks as a list, a board, and a timeline,
//! idles after some of them, types into the quick switcher and the message search,
//! changes something after many pages were visited, walks through a crowded
//! office, prints what each part cost, and quits. With a picture in
//! `INUPM_PERF_PHOTO`, everyone has a photo.

use std::{
    cell::Cell,
    path::Path,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, AppContext, Context, Entity, IntoElement, ListOffset, Styled, Task, Window, canvas,
    component::WindowExt, px,
};
use inupm_domain::{
    ConversationId, MessageFilter, MessagePath, ProjectId, ReactionKind, Workspace, mock,
};
use inupm_office::Direction;
use inupm_tasks::{Layout, Scope};
use inupm_ui::{Crop, read_photo};

use crate::{Mode, Shell};

const LARGE_CONVERSATION: ConversationId = ConversationId(2);
const WARM_UP: usize = 60;
const SAMPLES: usize = 300;
/// Longer than the caret of the composer blinks, which is 10 seconds.
const IDLE: Duration = Duration::from_secs(16);
const PROJECT: ProjectId = ProjectId(1);
const TASKS: usize = 5_000;
const EXTRAS: usize = 84;
const MOVING: usize = 30;
/// Typed one after another, so every frame searches again.
const QUERIES: [&str; 6] = ["t", "ta", "tam", "gudang", "pg 12", "rani"];

thread_local! {
    static STARTED: Cell<Option<Instant>> = const { Cell::new(None) };
    static PAINTED: Cell<(usize, Option<Instant>)> = const { Cell::new((0, None)) };
}

/// Notes when the application began. Call it before anything else.
pub fn begin() {
    STARTED.set(Some(Instant::now()));
}

/// Notes when a frame finished painting. Must be the last child of the window.
pub fn marker() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, (), _, _| {
            let now = Instant::now();
            if let Some(started) = STARTED.take() {
                println!("first frame after {:.0} ms", millis(now - started));
            }
            PAINTED.set((PAINTED.get().0 + 1, Some(now)));
        },
    )
    .absolute()
    .size_0()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    WarmUp,
    Scroll,
    Idle,
    List,
    Board,
    Calendar,
    IdleBoard,
    Timeline,
    IdleTimeline,
    Search,
    Messages,
    Change,
    EnterOffice,
    Walk,
}

struct Probe {
    shell: Entity<Shell>,
    phase: Phase,
    frame: usize,
    started: Option<Instant>,
    costs: Vec<Duration>,
    intervals: Vec<Duration>,
    /// Frames drawn while another window was in front.
    behind: usize,
    idle: Option<Task<()>>,
}

pub fn start(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) {
    let probe = cx.new(|_| Probe {
        shell: shell.clone(),
        phase: Phase::WarmUp,
        frame: 0,
        started: None,
        costs: Vec::new(),
        intervals: Vec::new(),
        behind: 0,
        idle: None,
    });
    if let Some(path) = std::env::var_os("INUPM_PERF_PHOTO") {
        give_photos(path.as_ref(), &shell.read(cx).workspace().clone(), cx);
    }
    shell.update(cx, |shell, cx| {
        shell.open_conversation(LARGE_CONVERSATION, window, cx);
    });
    probe.update(cx, |_, cx| cx.on_next_frame(window, Probe::tick));
    // The probe has no owner in the interface, and lives until the app quits.
    std::mem::forget(probe);
}

/// Everyone gets another part of the same picture.
fn give_photos(path: &Path, workspace: &Entity<Workspace>, cx: &mut App) {
    let Ok(image) = read_photo(path, &cx.svg_renderer()) else {
        println!("the photo could not be read");
        return;
    };
    workspace.update(cx, |workspace, cx| {
        mock::give_photos(workspace, |member| {
            let mut crop = Crop::new(&image);
            crop.set_zoom(2.);
            let place = u16::try_from(member.0 % 9).unwrap_or(0);
            crop.drag(f32::from(place % 3) - 1., f32::from(place / 3) - 1.);
            crop.cut(&image)
        });
        cx.notify();
    });
}

impl Probe {
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if let Some(started) = self.started {
            self.intervals.push(now - started);
            if let Some(painted) = PAINTED.get().1.filter(|painted| *painted > started) {
                self.costs.push(painted - started);
            }
        }
        self.started = Some(now);
        self.behind += usize::from(!window.is_window_active());
        self.frame += 1;

        match self.phase {
            Phase::WarmUp if self.frame > WARM_UP => {
                println!("window active: {}", window.is_window_active());
                self.enter(Phase::Scroll);
            }
            Phase::Scroll if self.frame > SAMPLES => {
                self.report("scroll 10,000 messages");
                self.enter(Phase::Idle);
                self.wait(window, cx);
                return;
            }
            Phase::Scroll => self.scroll(cx),
            Phase::List if self.frame > SAMPLES => {
                self.report("scroll 5,000 tasks as a list");
                self.show_tasks(Layout::Board, window, cx);
                self.enter(Phase::Board);
            }
            Phase::Board if self.frame > SAMPLES => {
                self.report("scroll 5,000 tasks as a board");
                self.show_tasks(Layout::Calendar, window, cx);
                self.enter(Phase::Calendar);
            }
            Phase::Calendar if self.frame > SAMPLES => {
                self.report("turn the months of 5,000 tasks");
                self.show_tasks(Layout::Board, window, cx);
                self.enter(Phase::IdleBoard);
                self.wait(window, cx);
                return;
            }
            Phase::Calendar => {
                let forward = self.frame.is_multiple_of(2);
                if let Some(tasks) = self.shell.read(cx).tasks().cloned() {
                    tasks.update(cx, |tasks, cx| tasks.turn_page(forward, cx));
                }
            }
            Phase::Timeline if self.frame > SAMPLES => {
                self.report("scroll 5,000 tasks as a timeline");
                self.enter(Phase::IdleTimeline);
                self.wait(window, cx);
                return;
            }
            Phase::List | Phase::Board | Phase::Timeline => self.scroll_tasks(cx),
            Phase::Search if self.frame > SAMPLES => {
                self.report("search 5,000 tasks");
                window.close_dialog(cx);
                self.enter(Phase::Messages);
            }
            Phase::Search => self.search(window, cx),
            Phase::Messages if self.frame > SAMPLES => {
                self.report("search 10,000 messages");
                self.visit_all(window, cx);
                self.enter(Phase::Change);
            }
            Phase::Change if self.frame > SAMPLES => {
                self.report("react to a message after visiting many pages");
                self.enter(Phase::EnterOffice);
            }
            Phase::Change => self.change(cx),
            Phase::Messages => {
                let words = QUERIES[self.frame % QUERIES.len()].into();
                self.shell.update(cx, |shell, cx| {
                    shell.open_search(Some((words, MessageFilter::default())), window, cx);
                });
            }
            Phase::EnterOffice if self.frame == 1 => self.enter_office(window, cx),
            Phase::EnterOffice => {
                if let Some(first) = self.costs.first() {
                    println!("first office frame: {:.2} ms", millis(*first));
                }
                self.enter(Phase::Walk);
            }
            Phase::Walk if self.frame > SAMPLES => {
                self.report("walk among 100 people");
                cx.quit();
                return;
            }
            Phase::Walk => self.walk(window, cx),
            Phase::WarmUp | Phase::Idle | Phase::IdleBoard | Phase::IdleTimeline => {}
        }
        cx.on_next_frame(window, Self::tick);
    }

    fn enter(&mut self, phase: Phase) {
        self.phase = phase;
        self.frame = 0;
        self.started = None;
        self.costs.clear();
        self.intervals.clear();
        self.behind = 0;
    }

    fn scroll(&self, cx: &mut Context<Self>) {
        let offset = ListOffset {
            item_ix: 9_000 - self.frame * 2,
            offset_in_item: px(0.),
        };
        if let Some(scroller) = self.shell.read(cx).chat().read(cx).scroller().cloned() {
            scroller.update(cx, |scroller, cx| scroller.scroll_to_offset(offset, cx));
        }
    }

    fn workspace(&self, cx: &App) -> Entity<Workspace> {
        self.shell.read(cx).workspace().clone()
    }

    fn show_tasks(&self, layout: Layout, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.update(cx, |shell, cx| {
            shell.open_tasks(Scope::Project(PROJECT), window, cx);
            if let Some(tasks) = shell.tasks() {
                tasks.update(cx, |tasks, cx| tasks.set_layout(layout, cx));
            }
        });
    }

    fn scroll_tasks(&self, cx: &mut Context<Self>) {
        let row = self.frame;
        if let Some(tasks) = self.shell.read(cx).tasks().cloned() {
            tasks.update(cx, |tasks, cx| tasks.scroll_to_row(row, cx));
        }
    }

    fn search(&self, window: &mut Window, cx: &mut Context<Self>) {
        let query = QUERIES[self.frame % QUERIES.len()];
        self.shell.update(cx, |shell, cx| match shell.switcher() {
            Some(switcher) => switcher.read(cx).palette().update(cx, |palette, cx| {
                palette.set_query(query, window, cx);
            }),
            None => shell.open_switcher(window, cx),
        });
    }

    fn wait(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = match self.phase {
            Phase::Idle => "chat",
            Phase::IdleTimeline => "timeline",
            _ => "board",
        };
        self.idle = Some(cx.spawn_in(window, async move |this, cx| {
            // Fades that began while scrolling end within the first half.
            for half in ["first", "second"] {
                let before = PAINTED.get().0;
                cx.background_executor().timer(IDLE / 2).await;
                let frames = PAINTED.get().0 - before;
                println!("idle {place}: {half} half, {frames} frames painted");
            }
            // An error means the window closed.
            _ = this.update_in(cx, |this, window, cx| {
                if this.phase == Phase::Idle {
                    this.workspace(cx).update(cx, |workspace, cx| {
                        mock::add_tasks(workspace, PROJECT, TASKS);
                        cx.notify();
                    });
                    this.show_tasks(Layout::List, window, cx);
                    this.enter(Phase::List);
                } else if this.phase == Phase::IdleBoard {
                    this.show_tasks(Layout::Timeline, window, cx);
                    this.enter(Phase::Timeline);
                } else {
                    this.enter(Phase::Search);
                }
                cx.on_next_frame(window, Self::tick);
            });
        }));
    }

    /// A page that was visited stays, and follows what changes.
    fn visit_all(&self, window: &mut Window, cx: &mut Context<Self>) {
        let projects = self.workspace(cx).read(cx).projects();
        let projects: Vec<_> = projects.into_iter().map(|project| project.id).collect();
        self.shell.update(cx, |shell, cx| {
            shell.open_tasks(Scope::Mine, window, cx);
            for project in projects {
                shell.open_tasks(Scope::Project(project), window, cx);
            }
            shell.open_saved(window, cx);
            shell.open_drafts(window, cx);
            shell.open_threads(window, cx);
            shell.open_conversation(LARGE_CONVERSATION, window, cx);
        });
    }

    fn change(&self, cx: &mut Context<Self>) {
        self.workspace(cx).update(cx, |workspace, cx| {
            let chat = workspace.conversation(LARGE_CONVERSATION);
            let last = chat.and_then(|chat| chat.messages.last());
            if let Some(id) = last.map(|message| message.id) {
                let path = MessagePath::in_chat(LARGE_CONVERSATION, id);
                workspace.toggle_reaction(path, &ReactionKind::Seen);
                cx.notify();
            }
        });
    }

    fn enter_office(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.update(cx, |shell, cx| {
            shell.set_mode(Mode::Office, false, window, cx);
            if let Some(office) = shell.office() {
                office.update(cx, |office, cx| {
                    office.add_extras(EXTRAS, MOVING, window, cx);
                });
            }
        });
    }

    fn walk(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.frame % 90 != 1 {
            return;
        }
        let direction = match self.frame / 90 % 4 {
            0 => Direction::Right,
            1 => Direction::Down,
            2 => Direction::Left,
            _ => Direction::Up,
        };
        if let Some(office) = self.shell.read(cx).office().cloned() {
            office.update(cx, |office, cx| {
                office.stop();
                office.walk(direction, window, cx);
            });
        }
    }

    fn report(&self, name: &str) {
        let line = |label: &str, values: &[Duration]| {
            let mut sorted = values.to_vec();
            sorted.sort_unstable();
            let at = |percent: usize| {
                sorted
                    .get(sorted.len().saturating_sub(1) * percent / 100)
                    .map_or(0., |value| millis(*value))
            };
            println!(
                "{name}: {label} p50 {:.2} p95 {:.2} p99 {:.2} max {:.2} ms, n={}",
                at(50),
                at(95),
                at(99),
                at(100),
                sorted.len()
            );
        };
        line("work", &self.costs);
        line("interval", &self.intervals);
        if self.behind > 0 {
            println!("{name}: {} frames behind another window", self.behind);
        }
    }
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.
}
