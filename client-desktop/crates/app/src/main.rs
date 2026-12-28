// A program of Windows otherwise opens a console next to its window.
#![cfg_attr(
    not(any(debug_assertions, feature = "perf")),
    windows_subsystem = "windows"
)]

fn main() {
    inupm::run();
}
