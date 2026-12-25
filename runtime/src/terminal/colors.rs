//! How a terminal looks. The host answers its programs with these colors, and every app draws with them.

use super::TerminalLook;

/// Colors are `0xRRGGBB`.
#[derive(Debug, Clone, Copy)]
pub struct TerminalColors {
    pub foreground: u32,
    pub background: u32,
    pub cursor: u32,
    pub selection_background: u32,
    pub selection_foreground: u32,
    pub ansi: [u32; 16],
    /// Text with less contrast shows in black or white.
    pub minimum_contrast: f64,
}

impl TerminalLook {
    pub const fn colors(self) -> TerminalColors {
        match self {
            Self::Dark => TerminalColors {
                foreground: 0xe8e1d9,
                background: 0x0d0b09,
                cursor: 0xcc7a45,
                selection_background: 0x5c3825,
                selection_foreground: 0xe8e1d9,
                ansi: [
                    0x1a1613, 0xc44040, 0x52b36b, 0xc4993d, 0x5d8ec7, 0xb06dba, 0x5dafa6, 0xc4b8a8,
                    0x8c7a6f, 0xd66060, 0x6dcc85, 0xd6b35d, 0x7daad9, 0xc88dd0, 0x7dc7be, 0xe8e1d9,
                ],
                minimum_contrast: 1.1,
            },
            Self::Light => TerminalColors {
                foreground: 0x2a1d15,
                background: 0xfaf6ee,
                cursor: 0xb85a26,
                selection_background: 0xf0dfcb,
                selection_foreground: 0x2a1d15,
                ansi: [
                    0x2a1d15, 0xb23a32, 0x2f7d54, 0x7e5e12, 0x2e64a8, 0x8f3f9c, 0x1f7a74, 0x7d6b5f,
                    0x5e4d42, 0xc4453b, 0x3a8f60, 0x94701a, 0x3a74be, 0xa24db0, 0x2a8f88, 0x9a8778,
                ],
                minimum_contrast: 3.0,
            },
        }
    }
}

/// The memory that an app gives to the lines above the screen. Ghostty takes it in pages.
pub fn scrollback_bytes(lines: usize) -> usize {
    const LINE: usize = 2_400;
    const PAGE: usize = 512 * 1024;
    (lines * LINE).div_ceil(PAGE).max(2) * PAGE
}
