//! Sizes, looks and snapshots of a terminal.

use bytes::Bytes;
use serde::{Deserialize, Serialize};

const MAX_TERMINAL_ROWS: u16 = 512;
const MAX_TERMINAL_COLS: u16 = 1024;

pub const TERMINAL_CHECKPOINT_SCHEMA_VERSION: u32 = 6;

pub const TERMINAL_SNAPSHOT_TEXT_MAX_BYTES: usize = 8 * 1024 * 1024;

pub const TERMINAL_IMAGE_STORAGE_MAX_BYTES: u64 = ghostty_vt::IMAGE_STORAGE_MAX_BYTES;

pub const TERMINAL_SNAPSHOT_MAX_BYTES: usize = TERMINAL_SNAPSHOT_TEXT_MAX_BYTES
    + 4 * TERMINAL_IMAGE_STORAGE_MAX_BYTES as usize
    + 4 * 1024 * 1024;

pub const TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES: u64 = 4 * 1024 * 1024;

pub const TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES: u64 = 16 * 1024 * 1024;

#[cfg(any(feature = "host", test))]
pub(crate) const fn snapshot_limits(image_data_bytes: u64) -> ghostty_vt::SnapshotLimits {
    ghostty_vt::SnapshotLimits {
        text_bytes: TERMINAL_SNAPSHOT_TEXT_MAX_BYTES,
        total_bytes: TERMINAL_SNAPSHOT_MAX_BYTES,
        image_data_bytes,
    }
}

pub const TERMINAL_INPUT_MAX_BYTES: usize = 1024 * 1024;

pub(crate) const TERMINAL_TITLE_MAX_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellPixels {
    #[serde(rename = "cellWidthPixels")]
    pub width: u32,
    #[serde(rename = "cellHeightPixels")]
    pub height: u32,
}

/// A new size of a terminal, and its place between the parts of the output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resize {
    pub rows: u16,
    pub cols: u16,
    #[serde(flatten)]
    pub cell: CellPixels,
    pub at_sequence: u64,
}

impl CellPixels {
    pub fn within(width_pixels: u32, height_pixels: u32, size: TerminalSize) -> Self {
        Self {
            width: width_pixels / u32::from(size.cols),
            height: height_pixels / u32::from(size.rows),
        }
    }

    pub fn pty_pixels(self, size: TerminalSize) -> (Option<u16>, Option<u16>) {
        let pixels = |cells: u16, cell: u32| {
            u32::from(cells)
                .checked_mul(cell)
                .and_then(|pixels| u16::try_from(pixels).ok())
                .filter(|&pixels| pixels > 0)
        };
        (
            pixels(size.cols, self.width),
            pixels(size.rows, self.height),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSize {
    rows: u16,
    cols: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid terminal size {rows}x{cols}")]
pub struct TerminalSizeError {
    pub rows: u16,
    pub cols: u16,
}

impl TerminalSize {
    pub fn new(rows: u16, cols: u16) -> Result<Self, TerminalSizeError> {
        if !(1..=MAX_TERMINAL_ROWS).contains(&rows) || !(1..=MAX_TERMINAL_COLS).contains(&cols) {
            return Err(TerminalSizeError { rows, cols });
        }
        Ok(Self { rows, cols })
    }

    pub fn rows(self) -> u16 {
        self.rows
    }

    pub fn cols(self) -> u16 {
        self.cols
    }
}

impl Default for TerminalSize {
    fn default() -> Self {
        Self {
            rows: 32,
            cols: 120,
        }
    }
}

/// The size of a view of a terminal. A view that does not know its pixels has no cell size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "SentSize", into = "SentSize")]
pub(crate) struct ViewSize {
    pub(crate) grid: TerminalSize,
    pub(crate) cell: Option<CellPixels>,
}

impl ViewSize {
    /// `pixels` are the width and height of the view and of one cell, or all zero.
    pub(crate) fn new(rows: u16, cols: u16, pixels: [u32; 4]) -> crate::Result<Self> {
        let grid = TerminalSize::new(rows, cols)
            .map_err(|error| crate::Error::Invalid(error.to_string()))?;
        if pixels == [0; 4] {
            return Ok(Self { grid, cell: None });
        }
        let [width, height, cell_width, cell_height] = pixels;
        let cell = CellPixels {
            width: cell_width,
            height: cell_height,
        };
        match cell.pty_pixels(grid) {
            (Some(across), Some(down))
                if (u32::from(across), u32::from(down)) == (width, height) =>
            {
                Ok(Self {
                    grid,
                    cell: Some(cell),
                })
            }
            _ => Err(crate::Error::Invalid(format!(
                "invalid terminal pixels {width}x{height} with {cell_width}x{cell_height} cells"
            ))),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SentSize {
    rows: u16,
    cols: u16,
    width_pixels: u32,
    height_pixels: u32,
    cell_width_pixels: u32,
    cell_height_pixels: u32,
}

impl TryFrom<SentSize> for ViewSize {
    type Error = crate::Error;

    fn try_from(sent: SentSize) -> crate::Result<Self> {
        let pixels = [
            sent.width_pixels,
            sent.height_pixels,
            sent.cell_width_pixels,
            sent.cell_height_pixels,
        ];
        Self::new(sent.rows, sent.cols, pixels)
    }
}

impl From<ViewSize> for SentSize {
    fn from(ViewSize { grid, cell }: ViewSize) -> Self {
        let cell = cell.unwrap_or_default();
        Self {
            rows: grid.rows,
            cols: grid.cols,
            width_pixels: u32::from(grid.cols) * cell.width,
            height_pixels: u32::from(grid.rows) * cell.height,
            cell_width_pixels: cell.width,
            cell_height_pixels: cell.height,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum TerminalLook {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum TerminalFace {
    #[default]
    Terminal,
    Chat,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SessionView {
    face: Option<TerminalFace>,
    canvas: crate::canvas::CanvasView,
}

impl SessionView {
    pub(crate) fn new(face: Option<TerminalFace>, canvas: Option<&crate::canvas::Canvas>) -> Self {
        Self {
            face,
            canvas: canvas.map_or_default(crate::canvas::Canvas::view),
        }
    }
}

#[cfg(feature = "host")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatAgent {
    pub face: TerminalFace,
    pub helpers: u8,
    pub runs: Option<AgentRuns>,
    pub plan: Option<std::sync::Arc<crate::agents::GroupedPlan>>,
}

#[cfg(feature = "host")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentRuns {
    pub agent: crate::agents::Agent,
    pub settings: crate::agents::AgentSettings,
}

pub(crate) const fn no_helpers(helpers: &u8) -> bool {
    *helpers == 0
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalMetadata {
    pub connected_users: Vec<String>,
    pub directory: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_dir: Option<String>,
    pub title: Option<String>,
    pub program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Box<crate::agents::AgentSettings>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<Box<crate::agents::AgentSettings>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<super::ProgramStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<super::TerminalContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<Box<crate::canvas::Canvas>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub screen_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<TerminalFace>,
    #[serde(default, skip_serializing_if = "no_helpers")]
    pub helpers: u8,
    pub look: TerminalLook,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<crate::worktree::WorktreeChanges>,
}

impl TerminalMetadata {
    /// Whether its title is new since `before` and nothing else. Then `before` has the new title.
    pub(crate) fn only_title_differs(&self, before: &mut Self) -> bool {
        let title = std::mem::replace(&mut before.title, self.title.clone());
        title != self.title && before == self
    }

    #[cfg(feature = "host")]
    pub(crate) fn view(&self) -> SessionView {
        SessionView::new(self.face, self.canvas.as_deref())
    }

    pub fn is_valid(&self) -> bool {
        self.connected_users.len() <= crate::protocol::TERMINAL_VIEWERS_MOST
            && self
                .connected_users
                .iter()
                .all(|id| uuid::Uuid::parse_str(id).is_ok())
            && self.directory.as_deref().is_none_or(is_valid_folder)
            && self.repository_dir.as_deref().is_none_or(is_valid_folder)
            && self
                .title
                .as_ref()
                .is_none_or(|title| title.len() <= TERMINAL_TITLE_MAX_BYTES)
            && self
                .program
                .as_deref()
                .is_none_or(crate::agents::is_agent_name)
            && [&self.settings, &self.pending]
                .into_iter()
                .flatten()
                .all(|settings| settings.is_valid())
            && self
                .status
                .as_ref()
                .is_none_or(super::ProgramStatus::is_valid)
            && self
                .context
                .as_ref()
                .is_none_or(super::TerminalContext::is_valid)
            && self
                .canvas
                .as_deref()
                .is_none_or(crate::protocol::check::Checked::is_valid)
    }
}

pub(crate) fn is_valid_folder(value: &str) -> bool {
    value.len() <= 4096
        && !value.chars().any(char::is_control)
        && (value.starts_with('/') || (value.len() > 2 && is_windows_path(value)))
}

fn is_windows_path(path: &str) -> bool {
    path.starts_with(r"\\")
        || matches!(path.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
}

/// The last name in the path of a folder on any computer. The root goes by its path.
pub(crate) fn folder_name(path: &str) -> &str {
    let windows = is_windows_path(path);
    let mut names = path.rsplit(|sign| sign == '/' || (windows && sign == '\\'));
    names.find(|name| !name.is_empty()).unwrap_or(path)
}

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    pub metadata: Option<Box<TerminalMetadata>>,
    size: TerminalSize,
    cell: CellPixels,
    snapshot: Bytes,
    pub console: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TerminalCheckpointError {
    #[error(transparent)]
    InvalidSize(#[from] TerminalSizeError),
    #[error("terminal snapshot is {actual} bytes; maximum is {maximum}")]
    SnapshotTooLarge { actual: usize, maximum: usize },
    #[error("terminal snapshot does not start with a terminal record")]
    UnreadableSnapshot,
}

impl Checkpoint {
    pub fn new(snapshot: impl Into<Bytes>, console: bool) -> Result<Self, TerminalCheckpointError> {
        let snapshot = snapshot.into();
        if snapshot.len() > TERMINAL_SNAPSHOT_MAX_BYTES {
            return Err(TerminalCheckpointError::SnapshotTooLarge {
                actual: snapshot.len(),
                maximum: TERMINAL_SNAPSHOT_MAX_BYTES,
            });
        }
        let header = ghostty_vt::SnapshotHeader::read(&snapshot)
            .map_err(|_| TerminalCheckpointError::UnreadableSnapshot)?;
        let size = TerminalSize::new(header.rows, header.cols)?;
        Ok(Self {
            metadata: None,
            size,
            cell: CellPixels::within(header.width_px, header.height_px, size),
            snapshot,
            console,
        })
    }

    pub const fn size(&self) -> TerminalSize {
        self.size
    }

    pub const fn cell(&self) -> CellPixels {
        self.cell
    }

    pub const fn rows(&self) -> u16 {
        self.size.rows
    }

    pub const fn cols(&self) -> u16 {
        self.size.cols
    }

    pub fn snapshot(&self) -> &[u8] {
        &self.snapshot
    }
}
