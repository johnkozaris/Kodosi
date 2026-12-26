//! How a shell starts: its folder, its environment and the task that runs it.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use kodosi_pty::{KodosiPty, Start};
use tokio::{
    sync::{Semaphore, broadcast, mpsc, watch},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    TerminalSession,
    program::Program,
    record::{self, Record},
    screen::Screen,
    task::{Beside, Ending, Kept, Linked, Task},
    typing::Typing,
};
use crate::{
    Error, Result,
    agents::Agent,
    canvas::CanvasHandle,
    chat::SessionChat,
    terminal::{
        CellPixels, SessionChange, TerminalLook, TerminalMetadata, TerminalSize,
        emulator::SessionTerminalHandle,
        mailbox::{MOST_WAITING_INPUT, Mailbox},
        views::Views,
    },
};

const HOST_REQUESTS: usize = 64;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// All that a new session starts with.
pub(crate) struct NewSession {
    pub id: Uuid,
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub directory: PathBuf,
    pub prompt_marks: Option<PathBuf>,
    pub notes: Option<PathBuf>,
    /// What a restored session shows first.
    pub screen: Vec<u8>,
    pub grid: (TerminalSize, CellPixels),
    pub canvas: CanvasHandle,
    pub chat: SessionChat,
    pub look: watch::Receiver<TerminalLook>,
    pub files: PathBuf,
    pub changes: mpsc::Sender<SessionChange>,
}

#[cfg(test)]
impl NewSession {
    pub(crate) fn of(
        program: impl Into<PathBuf>,
        arguments: &[&str],
        directory: &Path,
    ) -> (Self, mpsc::Receiver<SessionChange>) {
        let (changes, heard) = mpsc::channel(128);
        let folder = std::env::temp_dir();
        let services = crate::canvas::CanvasServices::new(&folder, true, watch::channel(None).1);
        let new = Self {
            id: Uuid::now_v7(),
            program: program.into(),
            arguments: arguments.iter().map(ToString::to_string).collect(),
            directory: kodosi_os::fs::canonicalize(directory).expect("a folder"),
            prompt_marks: None,
            notes: None,
            screen: Vec::new(),
            grid: Default::default(),
            canvas: CanvasHandle::spawn(Uuid::now_v7(), &folder, services),
            chat: SessionChat::alone(),
            look: watch::channel(TerminalLook::Dark).1,
            files: folder.join(Uuid::now_v7().to_string()),
            changes,
        };
        (new, heard)
    }
}

impl TerminalSession {
    pub(crate) async fn spawn(new: NewSession) -> Result<Self> {
        let (session, task) = Task::open(new).await?;
        tokio::spawn(task.run());
        Ok(session)
    }
}

impl Task {
    pub(super) async fn open(new: NewSession) -> Result<(TerminalSession, Self)> {
        let NewSession {
            id,
            program,
            arguments,
            directory,
            prompt_marks,
            notes,
            screen,
            grid: (size, cell),
            canvas,
            chat,
            look: host_look,
            files,
            changes,
        } = new;
        let incarnation = Uuid::now_v7();
        let input_budget = Arc::new(Semaphore::new(MOST_WAITING_INPUT));
        let typing = Typing::new(id, &program, Arc::clone(&input_budget));
        let launch_directory = directory.clone();
        canvas.moved_to(directory.clone());
        let SessionChat {
            handle: chat,
            variables: chat_variables,
        } = chat;
        let look = *host_look.borrow();
        let (emulator, pty, reader) = tokio::task::spawn_blocking(move || -> Result<_> {
            let emulator = SessionTerminalHandle::spawn(size, screen, look)?;
            let variables = kodosi_variables(id, notes.as_deref(), chat_variables);
            let environment = variables
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect::<Vec<_>>();
            let (pty, reader) = KodosiPty::spawn(Start {
                program: &program,
                arguments: &arguments,
                directory: Some(&directory),
                rows: size.rows(),
                cols: size.cols(),
                environment: &environment,
                prompt_marks: prompt_marks.as_deref(),
                known: |words| Agent::started_by(words).map(Agent::name),
            })?;
            if let (Some(width), Some(height)) = cell.pty_pixels(size) {
                pty.resize(size.rows(), size.cols(), Some(width), Some(height))?;
            }
            Ok((emulator, pty, reader))
        })
        .await
        .map_err(|error| Error::Other(format!("Terminal startup failed: {error}")))??;
        let cancellation = CancellationToken::new();
        let (mailbox, steps) = Mailbox::new(cancellation.clone(), REQUEST_TIMEOUT, || {
            Error::Other("terminal request timed out".to_owned())
        });
        let (host_requests, host) = mpsc::channel(HOST_REQUESTS);
        let (output, _) = broadcast::channel(256);
        let (completed, completion) = watch::channel(None);
        let record = watch::Sender::new(TerminalMetadata {
            directory: Some(launch_directory.to_string_lossy().into_owned()),
            repository_dir: record::folder_of(crate::worktree::main_repository(&launch_directory)),
            look,
            ..TerminalMetadata::default()
        });
        let (press, keys) = mpsc::channel(1);
        let processes = cfg!(unix).then(|| pty.child_pid());
        let (waits, person) = watch::channel(false);
        chat.runs_in(processes, press, person).await;
        let (prompt, at_prompt) = watch::channel(false);
        let session = TerminalSession {
            incarnation_id: incarnation,
            process: kodosi_os::process::Identity::of(pty.child_pid()),
            canvas: canvas.clone(),
            chat: chat.clone(),
            record: record.clone(),
            prompt: at_prompt,
            mailbox,
            host_requests,
            output: output.clone(),
            completion,
            input_budget,
            files: files.clone(),
        };
        let task = Self {
            id,
            pty,
            reader,
            steps,
            host,
            ending: Ending {
                cancellation,
                completed,
                reason: None,
                done: None,
            },
            screen: Screen::new(incarnation, emulator, (size, cell), output),
            controllers: Views::default(),
            typing,
            program: Program::new(chat.linked()),
            record: Record::new(id, record, waits, prompt, changes),
            viewers: crate::canvas::Viewers::of(canvas.clone()),
            beside: Beside {
                state: canvas.state(),
                due: false,
                window: canvas.desktop.subscribe(),
                screen: canvas.screen_state(),
                canvas,
            },
            linked: Linked {
                agent: chat.linked(),
                runs: None,
                keys,
                chat,
            },
            host_look,
            kept: Kept {
                folder: files,
                saving: JoinSet::new(),
            },
        };
        Ok((session, task))
    }
}

fn session_path() -> Option<String> {
    let inherited = std::env::var_os("PATH").filter(|path| !path.is_empty())?;
    if cfg!(windows) {
        return None;
    }
    let with_command = std::env::current_exe()
        .ok()
        .and_then(|program| path_with_command(&inherited, program.parent()?));
    let listed = with_command
        .as_deref()
        .map_or(inherited.as_os_str(), std::ffi::OsStr::new);
    kodosi_os::fs::home_dir()
        .ok()
        .and_then(|home| crate::agents::path_with_installed_agents(listed, &home))
        .and_then(|path| path.into_string().ok())
        .or(with_command)
}

fn kodosi_variables(
    id: Uuid,
    notes: Option<&Path>,
    chat: Vec<(&'static str, String)>,
) -> Vec<(&'static str, String)> {
    let mut variables = vec![
        ("KODOSI_SESSION_ID", id.to_string()),
        ("KODOSI_VERSION", crate::PRODUCT_VERSION.to_owned()),
        (
            crate::agents::CONTEXT_VARIABLE,
            crate::skills::CONTEXT.trim().to_owned(),
        ),
    ];
    variables.extend(chat);
    variables.extend(session_path().map(|path| ("PATH", path)));
    variables.extend(notes.map(crate::agents::variables).unwrap_or_default());
    variables
}

fn path_with_command(path: &std::ffi::OsStr, folder: &Path) -> Option<String> {
    if !folder.join("kodosi").is_file() {
        return None;
    }
    let others = std::env::split_paths(path).filter(|other| other.as_path() != folder);
    std::env::join_paths(std::iter::once(folder.to_path_buf()).chain(others))
        .ok()?
        .into_string()
        .ok()
}
