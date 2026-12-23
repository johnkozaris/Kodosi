//! What a terminal tells while it reads, and what it asks. Ghostty calls these functions from `write` and `resize`.

use std::{
    ffi::c_void,
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    slice,
};

use ghostty_vt_sys::*;

use crate::{ColorScheme, result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    PtyWrite(Vec<u8>),
    Bell,
    Title(Vec<u8>),
    Pwd(Vec<u8>),
    DesktopNotification {
        title: Vec<u8>,
        body: Vec<u8>,
    },
    ProgramStatus(ProgramStatus),
    Progress {
        state: ProgressState,
        progress: Option<u8>,
    },
    Context(ContextSignal),
    Reset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextAction {
    Start,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextSignal {
    pub action: ContextAction,
    pub id: Vec<u8>,
    pub fields: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressState {
    Remove,
    Set,
    Error,
    Indeterminate,
    Pause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramStatusState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
    Clear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramStatusKind {
    Permission,
    Question,
    Auth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramStatus {
    pub state: ProgramStatusState,
    pub kind: Option<ProgramStatusKind>,
    pub progress: Option<u8>,
    pub id: Vec<u8>,
    pub app: Vec<u8>,
    pub title: Vec<u8>,
    pub message: Vec<u8>,
}

/// What the callbacks of one terminal share.
#[derive(Default)]
pub(crate) struct Callbacks {
    pub(crate) effects: Vec<Effect>,
    pub(crate) size: GhosttySizeReportSize,
    pub(crate) version: &'static str,
    pub(crate) color_scheme: ColorScheme,
    /// An effect got lost, so the terminal and its owner no longer agree.
    pub(crate) failed: bool,
    #[cfg(test)]
    pub(crate) panic_next: bool,
}

pub(crate) fn callbacks() -> [(GhosttyTerminalOption, *const c_void); 13] {
    [
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_WRITE_PTY,
            write_pty as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_BELL,
            bell as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_TITLE_CHANGED,
            title as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_PWD_CHANGED,
            pwd as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_CLIPBOARD_WRITE,
            clipboard_write as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_DESKTOP_NOTIFICATION,
            desktop_notification as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_PROGRAM_STATUS,
            program_status as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_PROGRESS_REPORT,
            progress_report as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_HIERARCHICAL_CONTEXT,
            context as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_RESET,
            reset as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_SIZE,
            size as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_COLOR_SCHEME,
            color_scheme as *const c_void,
        ),
        (
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_DEVICE_ATTRIBUTES,
            device_attributes as *const c_void,
        ),
    ]
}

/// Runs a callback. One that panics, or gives nothing because the library broke its word, fails the terminal.
fn callback<R>(
    userdata: *mut c_void,
    failure: R,
    operation: impl FnOnce(&mut Callbacks) -> Option<R>,
) -> R {
    let Some(state) = (unsafe { userdata.cast::<Callbacks>().as_mut() }) else {
        return failure;
    };
    let done = catch_unwind(AssertUnwindSafe(|| {
        #[cfg(test)]
        assert!(!mem::take(&mut state.panic_next), "injected callback panic");
        operation(state)
    }));
    done.ok().flatten().unwrap_or_else(|| {
        state.failed = true;
        failure
    })
}

fn text(string: &GhosttyString) -> Option<Vec<u8>> {
    if string.len == 0 {
        return Some(Vec::new());
    }
    if string.ptr.is_null() || string.len > isize::MAX as usize {
        return None;
    }
    Some(unsafe { slice::from_raw_parts(string.ptr, string.len) }.to_vec())
}

fn string_of(terminal: GhosttyTerminal, data: GhosttyTerminalData) -> Option<Vec<u8>> {
    let mut string = GhosttyString::default();
    let asked = unsafe { ghostty_terminal_get(terminal, data, (&raw mut string).cast()) };
    result(asked).ok()?;
    text(&string)
}

unsafe extern "C" fn write_pty(
    _: GhosttyTerminal,
    userdata: *mut c_void,
    data: *const u8,
    len: usize,
) {
    callback(userdata, (), |state| {
        let bytes = text(&GhosttyString { ptr: data, len })?;
        state.effects.push(Effect::PtyWrite(bytes));
        Some(())
    });
}

unsafe extern "C" fn bell(_: GhosttyTerminal, userdata: *mut c_void) {
    callback(userdata, (), |state| {
        state.effects.push(Effect::Bell);
        Some(())
    });
}

unsafe extern "C" fn title(terminal: GhosttyTerminal, userdata: *mut c_void) {
    callback(userdata, (), |state| {
        let title = string_of(terminal, GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_TITLE);
        state.effects.extend(title.map(Effect::Title));
        Some(())
    });
}

unsafe extern "C" fn pwd(terminal: GhosttyTerminal, userdata: *mut c_void) {
    callback(userdata, (), |state| {
        let pwd = string_of(terminal, GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_PWD);
        state.effects.extend(pwd.map(Effect::Pwd));
        Some(())
    });
}

unsafe extern "C" fn reset(_: GhosttyTerminal, userdata: *mut c_void) {
    callback(userdata, (), |state| {
        state.effects.push(Effect::Reset);
        Some(())
    });
}

/// The answer can lead to another callback, so nothing of this terminal is borrowed while it goes out.
unsafe extern "C" fn clipboard_write(
    _: GhosttyTerminal,
    userdata: *mut c_void,
    write: *const GhosttyClipboardWrite,
) {
    let write = unsafe { write.as_ref() };
    let Some((write, reply)) = write.and_then(|write| Some((write, write.reply?))) else {
        return callback(userdata, (), |_| None);
    };
    let response = GhosttyClipboardWriteReply {
        size: mem::size_of::<GhosttyClipboardWriteReply>(),
        result: if writes_text(write) {
            GhosttyClipboardWriteResult_GHOSTTY_CLIPBOARD_WRITE_RESULT_SUCCESS
        } else {
            GhosttyClipboardWriteResult_GHOSTTY_CLIPBOARD_WRITE_RESULT_UNSUPPORTED
        },
        remember: false,
    };
    unsafe { reply(write, &raw const response) };
}

const TEXT_MIME_TYPES: [&[u8]; 5] = [
    b"text/plain",
    b"text/plain;charset=utf-8",
    b"UTF8_STRING",
    b"TEXT",
    b"STRING",
];

fn writes_text(write: &GhosttyClipboardWrite) -> bool {
    if write.contents_len == 0 {
        return true;
    }
    if write.contents.is_null()
        || write.contents_len > isize::MAX as usize / mem::size_of::<GhosttyClipboardContent>()
    {
        return false;
    }
    let contents = unsafe { slice::from_raw_parts(write.contents, write.contents_len) };
    contents
        .iter()
        .filter_map(|content| text(&content.mime))
        .any(|mime| TEXT_MIME_TYPES.contains(&mime.as_slice()))
}

unsafe extern "C" fn desktop_notification(
    _: GhosttyTerminal,
    userdata: *mut c_void,
    notification: *const GhosttyTerminalDesktopNotification,
) {
    callback(userdata, (), |state| {
        let notification = unsafe { notification.as_ref() }?;
        state.effects.push(Effect::DesktopNotification {
            title: text(&notification.title)?,
            body: text(&notification.body)?,
        });
        Some(())
    });
}

unsafe extern "C" fn program_status(
    _: GhosttyTerminal,
    userdata: *mut c_void,
    report: *const GhosttyTerminalProgramStatus,
) {
    callback(userdata, (), |state| {
        let report = unsafe { report.as_ref() }?;
        let status = match report.state {
            GhosttyProgramStatusState_GHOSTTY_PROGRAM_STATUS_STATE_IDLE => ProgramStatusState::Idle,
            GhosttyProgramStatusState_GHOSTTY_PROGRAM_STATUS_STATE_WORKING => {
                ProgramStatusState::Working
            }
            GhosttyProgramStatusState_GHOSTTY_PROGRAM_STATUS_STATE_DONE => ProgramStatusState::Done,
            GhosttyProgramStatusState_GHOSTTY_PROGRAM_STATUS_STATE_BLOCKED => {
                ProgramStatusState::Blocked
            }
            GhosttyProgramStatusState_GHOSTTY_PROGRAM_STATUS_STATE_ERROR => {
                ProgramStatusState::Error
            }
            GhosttyProgramStatusState_GHOSTTY_PROGRAM_STATUS_STATE_CLEAR => {
                ProgramStatusState::Clear
            }
            _ => return Some(()),
        };
        let kind = match report.kind {
            GhosttyProgramStatusKind_GHOSTTY_PROGRAM_STATUS_KIND_PERMISSION => {
                Some(ProgramStatusKind::Permission)
            }
            GhosttyProgramStatusKind_GHOSTTY_PROGRAM_STATUS_KIND_QUESTION => {
                Some(ProgramStatusKind::Question)
            }
            GhosttyProgramStatusKind_GHOSTTY_PROGRAM_STATUS_KIND_AUTH => {
                Some(ProgramStatusKind::Auth)
            }
            _ => None,
        };
        state.effects.push(Effect::ProgramStatus(ProgramStatus {
            state: status,
            kind,
            progress: u8::try_from(report.progress).ok(),
            id: text(&report.id)?,
            app: text(&report.app)?,
            title: text(&report.title)?,
            message: text(&report.message)?,
        }));
        Some(())
    });
}

unsafe extern "C" fn context(
    _: GhosttyTerminal,
    userdata: *mut c_void,
    signal: *const GhosttyTerminalHierarchicalContext,
) {
    callback(userdata, (), |state| {
        let signal = unsafe { signal.as_ref() }?;
        let action = match signal.action {
            GhosttyHierarchicalContextAction_GHOSTTY_HIERARCHICAL_CONTEXT_ACTION_START => {
                ContextAction::Start
            }
            GhosttyHierarchicalContextAction_GHOSTTY_HIERARCHICAL_CONTEXT_ACTION_END => {
                ContextAction::End
            }
            _ => return Some(()),
        };
        state.effects.push(Effect::Context(ContextSignal {
            action,
            id: text(&signal.id)?,
            fields: text(&signal.fields)?,
        }));
        Some(())
    });
}

unsafe extern "C" fn progress_report(
    _: GhosttyTerminal,
    userdata: *mut c_void,
    report: *const GhosttyTerminalProgressReport,
) {
    callback(userdata, (), |state| {
        let report = unsafe { report.as_ref() }?;
        let progress = match report.state {
            GhosttyTerminalProgressState_GHOSTTY_TERMINAL_PROGRESS_STATE_REMOVE => {
                ProgressState::Remove
            }
            GhosttyTerminalProgressState_GHOSTTY_TERMINAL_PROGRESS_STATE_SET => ProgressState::Set,
            GhosttyTerminalProgressState_GHOSTTY_TERMINAL_PROGRESS_STATE_ERROR => {
                ProgressState::Error
            }
            GhosttyTerminalProgressState_GHOSTTY_TERMINAL_PROGRESS_STATE_INDETERMINATE => {
                ProgressState::Indeterminate
            }
            GhosttyTerminalProgressState_GHOSTTY_TERMINAL_PROGRESS_STATE_PAUSE => {
                ProgressState::Pause
            }
            _ => return Some(()),
        };
        state.effects.push(Effect::Progress {
            state: progress,
            progress: u8::try_from(report.progress)
                .ok()
                .filter(|progress| *progress <= 100),
        });
        Some(())
    });
}

pub(crate) unsafe extern "C" fn version(
    _: GhosttyTerminal,
    userdata: *mut c_void,
) -> GhosttyString {
    callback(userdata, GhosttyString::default(), |state| {
        Some(GhosttyString {
            ptr: state.version.as_ptr(),
            len: state.version.len(),
        })
    })
}

fn answer<T>(out: *mut T, value: T) -> Option<bool> {
    if out.is_null() {
        return None;
    }
    unsafe { out.write(value) };
    Some(true)
}

unsafe extern "C" fn size(
    _: GhosttyTerminal,
    userdata: *mut c_void,
    out: *mut GhosttySizeReportSize,
) -> bool {
    callback(userdata, false, |state| answer(out, state.size))
}

unsafe extern "C" fn color_scheme(
    _: GhosttyTerminal,
    userdata: *mut c_void,
    out: *mut GhosttyColorScheme,
) -> bool {
    callback(userdata, false, |state| {
        let scheme = match state.color_scheme {
            ColorScheme::Dark => GhosttyColorScheme_GHOSTTY_COLOR_SCHEME_DARK,
            ColorScheme::Light => GhosttyColorScheme_GHOSTTY_COLOR_SCHEME_LIGHT,
        };
        answer(out, scheme)
    })
}

unsafe extern "C" fn device_attributes(
    _: GhosttyTerminal,
    userdata: *mut c_void,
    out: *mut GhosttyDeviceAttributes,
) -> bool {
    const FEATURES: [u16; 3] = [
        GHOSTTY_DA_FEATURE_SELECTIVE_ERASE as u16,
        GHOSTTY_DA_FEATURE_ANSI_COLOR as u16,
        GHOSTTY_DA_FEATURE_CLIPBOARD as u16,
    ];
    callback(userdata, false, |_| {
        let mut attributes = GhosttyDeviceAttributes::default();
        attributes.primary.conformance_level = GHOSTTY_DA_CONFORMANCE_VT220 as u16;
        attributes.primary.features[..FEATURES.len()].copy_from_slice(&FEATURES);
        attributes.primary.num_features = FEATURES.len();
        attributes.secondary.device_type = GHOSTTY_DA_DEVICE_TYPE_VT220 as u16;
        answer(out, attributes)
    })
}
