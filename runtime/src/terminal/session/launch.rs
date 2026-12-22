//! How a shell starts: its folder, its environment and the actor that runs it.

use super::*;

impl TerminalSession {
    pub(crate) async fn spawn(
        id: Uuid,
        incarnation_id: Uuid,
        program: PathBuf,
        arguments: Vec<String>,
        directory: PathBuf,
        prompt_marks: Option<PathBuf>,
        notes: Option<PathBuf>,
        screen: Vec<u8>,
        (size, cell): (TerminalSize, CellPixels),
        canvas: CanvasHandle,
        chat: SessionChat,
        host_look: watch::Receiver<TerminalLook>,
        files: PathBuf,
        changes: mpsc::Sender<SessionChange>,
    ) -> Result<Self> {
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
        let (mailbox, commands) = Mailbox::new(cancellation.clone(), REQUEST_TIMEOUT, || {
            Error::Other("terminal request timed out".to_owned())
        });
        let (host_requests, host) = mpsc::channel(HOST_REQUESTS);
        let (output, _) = broadcast::channel(256);
        let (completed, completion) = watch::channel(None);
        let input_budget = Arc::new(Semaphore::new(MOST_WAITING_INPUT));
        let canvas_state = canvas.state();
        let screen_state = canvas.screen_state();
        let session = Self {
            incarnation_id,
            process: kodosi_os::process::Identity::of(pty.child_pid()),
            canvas: canvas.clone(),
            chat: chat.clone(),
            mailbox,
            host_requests,
            output: output.clone(),
            completion,
            input_budget: Arc::clone(&input_budget),
            files: files.clone(),
        };
        let actor = LocalActor {
            id,
            incarnation: incarnation_id,
            pty,
            reader,
            emulator,
            commands,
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
            host_stop_reply: None,
            program: None,
            account: None,
            agent: RunningAgent::default(),
            clear_line,
            shell,
            start: None,
            typed_line: None,
            output_at: None,
            prompt: false,
            viewers: crate::canvas::Viewers::of(canvas.clone()),
            local_view: false,
            presence_due: false,
            repository_directory: crate::worktree::main_repository(&launch_directory),
            working_directory: launch_directory,
            observed_directory: None,
            title: None,
            published_title: None,
            status: ProgramStatusRecords::default(),
            status_program: None,
            published_status: None,
            contexts: Contexts::default(),
            published_context: None,
            canvas,
            canvas_state,
            canvas_due: false,
            published_canvas: CanvasView::default(),
            screen_state,
            chat_linked: chat.linked(),
            published_chat: (None, 0, None),
            chat,
            host_look,
            look,
            files,
            saving: JoinSet::new(),
            stopped: false,
            rested: false,
            branch_changes: None,
            metadata_dirty: false,
            next_program_check: tokio::time::Instant::now() + Duration::from_secs(1),
            next_refresh: tokio::time::Instant::now(),
        };
        tokio::spawn(actor.run());
        Ok(session)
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
