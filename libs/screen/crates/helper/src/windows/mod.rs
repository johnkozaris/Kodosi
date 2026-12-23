mod app;
mod capture;
pub(crate) mod clipboard;
mod desktop;
mod duplicated;
mod hand;
mod input;
mod pointer;
mod power;
mod sources;

use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

pub(crate) fn run() {
    // SAFETY: the helper has no window yet.
    drop(unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) });
    app::run();
}
