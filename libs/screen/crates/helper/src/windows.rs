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

fn wide_name(units: &[u16]) -> String {
    let name = units
        .split_once(|&unit| unit == 0)
        .map_or(units, |(name, _)| name);
    String::from_utf16_lossy(name)
}

pub(crate) fn run() {
    // SAFETY: the helper has no window yet.
    drop(unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) });
    app::run();
}
