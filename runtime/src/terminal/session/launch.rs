//! How a shell starts: its folder, its environment and the actor that runs it.

use super::*;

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
        let (session, actor) = LocalActor::open(new).await?;
        tokio::spawn(actor.run());
        Ok(session)
    }
}

impl LocalActor {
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
        let clear_line = clear_line_keys(&program);
        let shell = crate::agents::shell_name(&program);
        let launch_directory = directory.clone();
        canvas.moved_to(directory.clone());
        let SessionChat {
            handle: chat,
            variables: chat_variables,
        } = chat;
        let look = *host_look.borrow();
        let (emulator, pty, reader) = tokio::task::spawn_blocking(move || -> Result<_> {
            let cwd = directory
                .to_str()
                .ok_or_else(|| Error::Invalid("working directory must be UTF-8".to_owned()))?;
            let emulator = SessionTerminalHandle::spawn(size, screen, look)?;
            let variables = kodosi_variables(id, notes.as_deref(), chat_variables);
            let environment = variables
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect::<Vec<_>>();
            let (pty, reader) = KodosiPty::spawn_program(
                &program,
                &arguments,
                Some(cwd),
                size.rows(),
                size.cols(),
                &environment,
                prompt_marks.as_deref(),
            )?;
            if let (Some(width), Some(height)) = cell.pty_pixels(size) {
                pty.resize(size.rows(), size.cols(), Some(width), Some(height))?;
            }
            Ok((emulator, pty, reader))
        })
        .await
        .map_err(|error| Error::Other(format!("Terminal startup failed: {error}")))??;
        #[cfg(unix)]
        chat.runs_in(pty.child_pid()).await;
        let cancellation = CancellationToken::new();
        let (mailbox, steps) = Mailbox::new(cancellation.clone(), REQUEST_TIMEOUT, || {
            Error::Other("terminal request timed out".to_owned())
        });
        let (host_requests, host) = mpsc::channel(HOST_REQUESTS);
        let (output, _) = broadcast::channel(256);
        let (completed, completion) = watch::channel(None);
        let (record, published) = watch::channel(TerminalMetadata {
            directory: Some(launch_directory.to_string_lossy().into_owned()),
            repository_dir: report::folder_of(crate::worktree::main_repository(&launch_directory)),
            look,
            ..TerminalMetadata::default()
        });
        let (prompt, at_prompt) = watch::channel(false);
        let input_budget = Arc::new(Semaphore::new(MOST_WAITING_INPUT));
        let canvas_state = canvas.state();
        let screen_state = canvas.screen_state();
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
            input_budget: Arc::clone(&input_budget),
            files: files.clone(),
        };
        let actor = Self {
            id,
            incarnation,
            pty,
            reader,
            emulator,
            steps,
            host,
            output,
            changes,
            cancellation,
            completed,
            input_budget,
            subscribers: Subscribers::default(),
            queue: VecDeque::new(),
            views: Views::default(),
            typed_at: None,
            line: None,
            resume: None,
            size,
            cell,
            sequence: 0,
            ends: None,
            ended: None,
            record,
            published,
            prompt,
            unheard: false,
            clear_line,
            shell,
            start: None,
            typed_line: None,
            output_at: None,
            viewers: crate::canvas::Viewers::of(canvas.clone()),
            observed_directory: None,
            title: None,
            status: ProgramStatusRecords::default(),
            status_program: None,
            contexts: Contexts::default(),
            canvas,
            canvas_state,
            canvas_due: false,
            screen_state,
            chat_linked: chat.linked(),
            runs: None,
            chat,
            host_look,
            files,
            saving: JoinSet::new(),
            rested: false,
            next_program_check: tokio::time::Instant::now() + Duration::from_secs(1),
            next_refresh: tokio::time::Instant::now(),
        };
        Ok((session, actor))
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
            crate::agents::CONTEXT.trim().to_owned(),
        ),
    ];
    variables.extend(chat);
    variables.extend(session_path().map(|path| ("PATH", path)));
    if let Some(notes) = notes {
        variables.extend(
            copilot_notes(notes).map(|folders| (crate::agents::COPILOT_INSTRUCTIONS, folders)),
        );
        variables.extend(
            crate::agents::plugin_dirs(notes)
                .map(|folders| (crate::agents::CLAUDE_PLUGINS, folders)),
        );
        variables.extend(
            crate::agents::skill_dirs(notes)
                .map(|folders| (crate::agents::COPILOT_SKILLS, folders)),
        );
    }
    variables
}

fn copilot_notes(folder: &Path) -> Option<String> {
    let folder = folder.to_str()?;
    Some(
        std::env::var(crate::agents::COPILOT_INSTRUCTIONS)
            .ok()
            .filter(|folders| !folders.is_empty())
            .map_or_else(
                || folder.to_owned(),
                |folders| format!("{folders},{folder}"),
            ),
    )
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

fn clear_line_keys(shell: &Path) -> &'static str {
    let stem = shell
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    if ["pwsh", "powershell", "cmd"]
        .iter()
        .any(|windows| windows.eq_ignore_ascii_case(stem))
    {
        "\x03"
    } else {
        "\x05\x15"
    }
}
