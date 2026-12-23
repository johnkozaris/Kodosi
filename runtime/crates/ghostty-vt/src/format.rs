//! What a terminal shows, as text or as a program would write it again.

use std::{mem::DropGuard, ptr};

use ghostty_vt_sys::*;

use crate::{Error, Terminal, pointer, result};

const MOST_BYTES: usize = 8 * 1024 * 1024;

const CLI_REPLAY_PREFIX: &[u8] = b"\x1b]8;;\x1b\\\x1b[0m\x1b[2J\x1b[H";
const CLI_REPLAY_SUFFIX: &[u8] = b"\x1b]8;;\x1b\\\x1b[0m";
const LEAVE_ALTERNATE_SCREEN: &[u8] = b"\x1b[?1049l";

pub(crate) struct Format {
    pub(crate) emit: GhosttyFormatterFormat,
    pub(crate) unwrap: bool,
    pub(crate) trim: bool,
    /// The state besides the text that goes with it.
    pub(crate) extras: u32,
    pub(crate) screen_only: bool,
}

impl Terminal {
    pub fn text(&mut self, history: bool) -> Result<String, Error> {
        let text = self.format(&Format {
            emit: GhosttyFormatterFormat_GHOSTTY_FORMATTER_FORMAT_PLAIN,
            unwrap: true,
            trim: true,
            extras: 0,
            screen_only: !history,
        })?;
        Ok(String::from_utf8_lossy_owned(text))
    }

    pub fn format_finite_cli_replay(&mut self) -> Result<Vec<u8>, Error> {
        let screen = self.format(&Format {
            emit: GhosttyFormatterFormat_GHOSTTY_FORMATTER_FORMAT_VT,
            unwrap: false,
            trim: false,
            extras: GHOSTTY_FORMATTER_EXTRA_CURSOR,
            screen_only: true,
        })?;
        Ok([CLI_REPLAY_PREFIX, &screen, CLI_REPLAY_SUFFIX].concat())
    }

    pub fn primary_history(&mut self) -> Result<Vec<u8>, Error> {
        if self.state()?.alternate_screen {
            self.write(LEAVE_ALTERNATE_SCREEN)?;
        }
        self.format(&Format {
            emit: GhosttyFormatterFormat_GHOSTTY_FORMATTER_FORMAT_VT,
            unwrap: true,
            trim: true,
            extras: GHOSTTY_FORMATTER_EXTRA_STYLE | GHOSTTY_FORMATTER_EXTRA_HYPERLINK,
            screen_only: false,
        })
    }

    pub(crate) fn format(&mut self, format: &Format) -> Result<Vec<u8>, Error> {
        let terminal = self.healthy()?;
        let screen = if format.screen_only {
            Some(self.screen()?)
        } else {
            None
        };
        let mut formatter = ptr::null_mut();
        result(unsafe {
            ghostty_formatter_terminal_new(ptr::null(), &raw mut formatter, terminal)
        })?;
        if formatter.is_null() {
            return Err(Error::InvalidValue);
        }
        let formatter = DropGuard::new(formatter, |formatter| unsafe {
            ghostty_formatter_free(formatter);
        });
        for (option, value) in [
            (
                GhosttyFormatterOption_GHOSTTY_FORMATTER_OPT_EMIT,
                pointer(&format.emit),
            ),
            (
                GhosttyFormatterOption_GHOSTTY_FORMATTER_OPT_UNWRAP,
                pointer(&format.unwrap),
            ),
            (
                GhosttyFormatterOption_GHOSTTY_FORMATTER_OPT_TRIM,
                pointer(&format.trim),
            ),
            (
                GhosttyFormatterOption_GHOSTTY_FORMATTER_OPT_EXTRAS,
                pointer(&format.extras),
            ),
            (
                GhosttyFormatterOption_GHOSTTY_FORMATTER_OPT_SELECTION,
                screen.as_ref().map_or(ptr::null(), pointer),
            ),
        ] {
            result(unsafe { ghostty_formatter_set(*formatter, option, value) })?;
        }

        let mut size = 0;
        let asked =
            unsafe { ghostty_formatter_format_buf(*formatter, ptr::null_mut(), 0, &raw mut size) };
        if asked != GhosttyResult_GHOSTTY_OUT_OF_SPACE {
            result(asked)?;
        }
        if size > MOST_BYTES {
            return Err(Error::LimitExceeded);
        }
        let mut bytes = vec![0; size];
        result(unsafe {
            ghostty_formatter_format_buf(*formatter, bytes.as_mut_ptr(), bytes.len(), &raw mut size)
        })?;
        if size > bytes.len() {
            return Err(Error::OutOfSpace);
        }
        bytes.truncate(size);
        Ok(bytes)
    }

    /// The rows that are in view when nobody scrolled.
    fn screen(&mut self) -> Result<GhosttySelection, Error> {
        let state = self.state()?;
        let corner = |x: u16, y: u16| {
            let point = GhosttyPoint {
                tag: GhosttyPointTag_GHOSTTY_POINT_TAG_ACTIVE,
                value: GhosttyPointValue {
                    coordinate: GhosttyPointCoordinate { x, y: u32::from(y) },
                },
            };
            let mut place = GhosttyGridRef::default();
            result(unsafe { ghostty_terminal_grid_ref(self.healthy()?, point, &raw mut place) })?;
            Ok(place)
        };
        Ok(GhosttySelection {
            start: corner(0, 0)?,
            end: corner(state.cols.saturating_sub(1), state.rows.saturating_sub(1))?,
            rectangle: false,
        })
    }
}
