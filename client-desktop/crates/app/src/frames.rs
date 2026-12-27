//! What the frames of the main window cost, for scripts: only in builds with the
//! `driver` feature, and only with `INUPM_FRAMES` set. Each second in which
//! something was painted is one line on stderr, so an idle window writes none.

use std::{
    cell::Cell,
    sync::LazyLock,
    time::{Duration, Instant},
};

use gpui_kit::{IntoElement, Styled, canvas};

static IS_ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("INUPM_FRAMES").is_some());

#[derive(Clone, Copy)]
struct Second {
    began: Instant,
    frames: u32,
    all: Duration,
    longest: Duration,
}

thread_local! {
    static FRAME: Cell<Option<Instant>> = const { Cell::new(None) };
    static SECOND: Cell<Option<Second>> = const { Cell::new(None) };
}

/// The window begins to render.
pub fn begin() {
    if *IS_ON {
        FRAME.set(Some(Instant::now()));
    }
}

/// Has to be painted last.
pub fn meter() -> Option<impl IntoElement> {
    IS_ON.then(|| {
        canvas(|_, _, _| {}, |_, (), _, _| painted())
            .absolute()
            .size_0()
    })
}

fn painted() {
    let Some(cost) = FRAME.take().map(|it| it.elapsed()) else {
        return;
    };
    let mut second = SECOND.get().unwrap_or(Second {
        began: Instant::now(),
        frames: 0,
        all: Duration::ZERO,
        longest: Duration::ZERO,
    });
    second.frames += 1;
    second.all += cost;
    second.longest = second.longest.max(cost);
    let is_over = second.began.elapsed() >= Duration::from_secs(1);
    SECOND.set((!is_over).then_some(second));
    if is_over {
        let (frames, longest) = (second.frames, second.longest.as_micros());
        let mean = second.all.as_micros() / u128::from(frames);
        eprintln!("frames {frames} mean {mean} us longest {longest} us");
    }
}
