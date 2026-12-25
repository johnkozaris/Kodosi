use kodosi_runtime::terminal::{TerminalLook, scrollback_bytes};

/// How a terminal looks. Colors are `0xRRGGBB`.
#[repr(C)]
pub struct KodosiTerminalColors {
    pub foreground: u32,
    pub background: u32,
    pub cursor: u32,
    pub selection_background: u32,
    pub selection_foreground: u32,
    pub ansi: [u32; 16],
    /// Text with less contrast shows in black or white.
    pub minimum_contrast: f64,
}

#[unsafe(no_mangle)]
pub extern "C" fn kodosi_terminal_colors(light: bool) -> KodosiTerminalColors {
    let look = if light {
        TerminalLook::Light
    } else {
        TerminalLook::Dark
    };
    let colors = look.colors();
    KodosiTerminalColors {
        foreground: colors.foreground,
        background: colors.background,
        cursor: colors.cursor,
        selection_background: colors.selection_background,
        selection_foreground: colors.selection_foreground,
        ansi: colors.ansi,
        minimum_contrast: colors.minimum_contrast,
    }
}

/// The memory for this many lines above the screen.
#[unsafe(no_mangle)]
pub extern "C" fn kodosi_terminal_scrollback_bytes(lines: usize) -> usize {
    scrollback_bytes(lines)
}
