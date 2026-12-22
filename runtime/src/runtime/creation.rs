//! How a session starts: its folder, its branch, its program and its agent.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::json;
use tokio::sync::mpsc;
use uuid::Uuid;

use super::{
    MAX_SESSIONS, Runtime,
    completion::Completion,
    local::{Local, StartedSession},
};
use crate::{
    Command, Config, Error, Result,
    agents::{AgentStart, Launch, Launcher, RunningAgent},
    protocol::{SessionEntry, parse_id},
    provider::{self, ConversationIdentity},
    terminal::{SessionChange, TerminalSession},
};

pub(super) fn shell(config: &Config) -> PathBuf {
    config
        .initial_shell
        .as_ref()
        .map_or_else(kodosi_os::process::default_shell, PathBuf::from)
}

async fn session_program(
    config: &Config,
    directory: &Path,
    notes: &Path,
    resume: Option<&ConversationIdentity>,
) -> Result<(PathBuf, Vec<String>)> {
    let Some(resume) = resume else {
        return Ok((shell(config), Vec::new()));
    };
    let root = provider::state_root(&config.home, resume.provider).map_err(Error::Invalid)?;
    let directory = provider::validate_resume(
        &root,
        resume.provider,
        directory
            .to_str()
            .ok_or_else(|| Error::Invalid("working directory is not UTF-8".to_owned()))?,
        &resume.native_conversation_id,
    )
    .await
    .map_err(Error::Invalid)?;
    let executable = crate::agents::executable(&shell(config), resume.provider.executable())
        .await
        .ok_or_else(|| Error::Refused(text!("The provider CLI is not installed.")))?;
    let resume_words = super::restore::resume_words(
        resume.provider.agent(),
        Some(&resume.native_conversation_id),
    )
    .ok_or_else(|| Error::Invalid("This agent continues no conversation.".to_owned()))?;
    // A direct resume skips the shell launcher, but still needs the provider chat link.
    let mut arguments = Vec::new();
    if resume.provider == provider::Provider::Copilot
        && let Some(plugin) = crate::agents::copilot_arguments(notes)
    {
        allow_copilot_link(root, directory).await;
        arguments.extend(plugin);
    }
    arguments.extend(resume_words);
    Ok((executable, arguments))
}

async fn start_line(
    config: &Config,
    launcher: &Arc<Launcher>,
    command: Option<&String>,
    agent: Option<&AgentStart>,
    prompt: Option<&String>,
    name: &str,
) -> Result<Option<Launch>> {
    let quoted = prompt.map(|prompt| crate::agents::quote(&shell(config), prompt.trim()));
    let Some(agent) = agent else {
        return Ok(command.map(|line| Launch {
            line: [Some(line.clone()), quoted]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" "),
            chat: false,
            quiet_settings: None,
            copilot_home: None,
            opens_in: None,
        }));
    };
    if config.manages_home() && agent.agent == crate::agents::Agent::Antigravity {
        mount_antigravity_plugin(
            config.home.clone(),
            crate::agents::notes_folder(&config.data_root),
        )
        .await;
    }
    let launch = launcher.line(agent, name).await.map_err(Error::Invalid)?;
    let line = match &quoted {
        Some(prompt) if launch.chat => {
            launch
                .line
                .replacen("kodosi acp", &format!("kodosi acp --prompt {prompt}"), 1)
        }
        _ => {
            let flag = agent.agent.prompt_flag().map(str::to_owned);
            [Some(launch.line), quoted.as_ref().and(flag), quoted]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ")
        }
    };
    Ok(Some(Launch {
        line,
        chat: launch.chat,
        quiet_settings: launch.quiet_settings,
        copilot_home: launch.copilot_home,
        opens_in: launch.opens_in,
    }))
}

async fn start_folder(
    config: &Config,
    working_dir: Option<&str>,
    worktrees: Option<&str>,
) -> Result<PathBuf> {
    let directory = working_dir.map_or_else(|| config.home.clone(), PathBuf::from);
    if !directory.is_absolute() || worktrees.is_some_and(|place| !Path::new(place).is_absolute()) {
        return Err(Error::Refused(text!(
            "Choose a folder by its full path on that computer."
        )));
    }
    let shown = directory.display().to_string();
    let directory = tokio::task::spawn_blocking(move || kodosi_os::fs::canonicalize(&directory))
        .await
        .map_err(std::io::Error::from)?
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => {
                Error::Refused(text!("There is no folder {folder}.", folder = &shown))
            }
            _ => Error::Io(error),
        })?;
    if !tokio::fs::metadata(&directory).await?.is_dir() {
        return Err(Error::Invalid(
            "working directory is not a directory".to_owned(),
        ));
    }
    Ok(directory)
}

struct Restored {
    screen: Option<PathBuf>,
    quiet_settings: Option<PathBuf>,
    chat: Option<crate::agents::Agent>,
}

async fn create_session(
    id: Uuid,
    cleanup: tokio_util::task::TaskTracker,
    config: Config,
    services: crate::canvas::CanvasServices,
    chat: crate::chat::SessionChat,
    look: tokio::sync::watch::Receiver<crate::terminal::TerminalLook>,
    launcher: &Arc<Launcher>,
    command: &Command,
    like: Option<RunningAgent>,
    restored: Restored,
    files: PathBuf,
    changes: mpsc::Sender<SessionChange>,
) -> Result<StartedSession> {
    let Restored {
        screen,
        quiet_settings,
        chat: restored_chat,
    } = restored;
    let Command::CreateSession {
        name,
        working_dir,
        resume,
        branch,
        worktrees,
        command: start,
        agent,
        prompt,
        like: like_terminal,
        size,
        ..
    } = command
    else {
        return Err(Error::Invalid("expected session creation".to_owned()));
    };
    let grid = size
        .map(crate::protocol::StartSize::geometry)
        .transpose()?
        .unwrap_or_default();
    let directory = start_folder(&config, working_dir.as_deref(), worktrees.as_deref()).await?;
    if like_terminal.is_some()
        && (start.is_some() || agent.is_some() || resume.is_some() || prompt.is_some())
    {
        return Err(Error::Invalid(
            "A session like another starts without a command, an agent, a conversation or a prompt."
                .to_owned(),
        ));
    }
    if branch.is_some() && resume.is_some() {
        return Err(Error::Invalid(
            "A conversation resumes in its own folder, not on a new branch.".to_owned(),
        ));
    }
    if (start.is_some() || agent.is_some()) && resume.is_some() {
        return Err(Error::Invalid(
            "A resumed conversation starts without a command.".to_owned(),
        ));
    }
    if start.is_some() && agent.is_some() {
        return Err(Error::Invalid(
            "Start either a command or an agent.".to_owned(),
        ));
    }
    let chat_handle = chat.handle.clone();
    let planned = async {
        let agent = match like {
            Some(running) => Some(launcher.start_like(running).await),
            None => agent.clone(),
        };
        start_line(
            &config,
            launcher,
            start.as_ref(),
            agent.as_ref(),
            prompt.as_ref(),
            name,
        )
        .await
    };
    let opened = Box::pin(async {
        let notes = crate::agents::notes_folder(&config.data_root);
        let (program, arguments) =
            session_program(&config, &directory, &notes, resume.as_ref()).await?;
        let worktree = match branch {
            Some(branch) => Some(
                crate::worktree::create(&directory, branch, worktrees.as_deref().map(Path::new))
                    .await?,
            ),
            None => None,
        };
        let directory = worktree
            .as_ref()
            .map_or_else(|| directory.clone(), |worktree| worktree.path.clone());
        // From here on one owner handles failed launch, cancellation and a late result.
        let mut started = StartedSession {
            cleanup,
            terminal: None,
            opens_chat: false,
            repository_dir: crate::worktree::main_repository(&directory),
            directory,
            worktree,
        };
        let screen = match screen {
            Some(file) => {
                tokio::task::spawn_blocking(move || super::restore::earlier_screen(&file))
                    .await
                    .unwrap_or_default()
            }
            None => Vec::new(),
        };
        started.terminal = Some(
            TerminalSession::spawn(
                id,
                Uuid::now_v7(),
                program,
                arguments,
                started.directory.clone(),
                Some(config.data_root.join("shell")),
                Some(notes),
                screen,
                grid,
                crate::canvas::CanvasHandle::spawn(
                    id,
                    &super::local::canvas_folder(&files),
                    services,
                ),
                chat,
                look,
                files,
                changes,
            )
            .await?,
        );
        Ok::<_, Error>(started)
    });
    let (start, opened) = tokio::join!(planned, opened);
    let mut started = opened?;
    let start = start?;
    let opens_chat = start
        .as_ref()
        .and_then(|start| start.opens_in)
        .or(restored_chat)
        .or_else(|| {
            let agent = resume.as_ref()?.provider.agent();
            launcher.choice().pick(agent).chat.then_some(agent)
        });
    if let Some(agent) = opens_chat {
        chat_handle.opens_in(Some(agent.name())).await;
    }
    if let Some(start) = start {
        let held_quiet = start.quiet_settings.or(quiet_settings);
        if let Some(settings) = held_quiet.clone() {
            launcher.hold_quiet(id, settings).await;
        }
        if let Some(home) = start.copilot_home {
            allow_copilot_link(home, started.directory.clone()).await;
        }
        let terminal = started.terminal.as_ref().ok_or(Error::Stopped)?;
        if let Err(error) = terminal.start(start.line) {
            if let Some(settings) = held_quiet {
                launcher.release_quiet_hold(id, settings).await;
            }
            return Err(error);
        }
    }
    started.opens_chat = opens_chat.is_some();
    Ok(started)
}

pub(super) async fn allow_copilot_link(home: PathBuf, folder: PathBuf) {
    let allowed =
        tokio::task::spawn_blocking(move || crate::agents::allow_copilot_link(&home, &folder))
            .await;
    if let Ok(Err(error)) = allowed {
        tracing::warn!(%error, "Copilot will ask before its chat can answer its questions");
    }
}

pub(super) async fn mount_antigravity_plugin(home: PathBuf, notes: PathBuf) {
    let mounted = tokio::task::spawn_blocking(move || {
        crate::agents::mount_antigravity_plugin(&home, &notes, true)
    })
    .await;
    if let Ok(Err(error)) = mounted {
        tracing::warn!(%error, "Kodosi's plugin for Antigravity CLI was not linked");
    }
}

impl Runtime {
    pub(super) fn create(&mut self, command: Command) -> Result<()> {
        let Command::CreateSession { request_id, .. } = &command else {
            return Err(Error::Invalid("expected session creation".to_owned()));
        };
        let existing = self.local.iter().find_map(|(id, local)| {
            (local.creation.request_id() == request_id).then_some((*id, &local.creation))
        });
        if let Some((id, existing)) = existing {
            if existing != &command {
                return Err(Error::Invalid(
                    "request ID was reused for another session".to_owned(),
                ));
            }
            self.publish_catalog();
            self.emit(json!({"type":"session.result", "requestId":request_id, "sessionId":id, "operation":"session.create"}));
            return Ok(());
        }
        let like = self.can_start(&command)?;
        self.begin_creation(command, like, None, None, None, None)
            .map(drop)
    }

    pub(super) fn can_start(&self, command: &Command) -> Result<Option<RunningAgent>> {
        let Command::CreateSession { resume, like, .. } = command else {
            return Err(Error::Invalid("expected session creation".to_owned()));
        };
        if let Some(resume) = resume
            && self.local.values().map(|local| &local.creation).chain(self.creating.values())
                .any(|command| matches!(command, Command::CreateSession { resume: Some(active), .. } if active == resume)) {
                return Err(Error::Refused(text!("This provider conversation is already running in Kodosi.")));
            }
        let like = match like {
            Some(terminal) => self.running_agent(terminal)?,
            None => None,
        };
        self.room_for_terminal()?;
        Ok(like)
    }

    fn room_for_terminal(&self) -> Result<()> {
        if self.local.len() + self.creating.len() >= MAX_SESSIONS {
            return Err(Error::Busy);
        }
        self.job_capacity()
    }

    fn running_agent(&self, terminal: &str) -> Result<Option<RunningAgent>> {
        let local = self
            .local
            .get(&parse_id(terminal)?)
            .filter(|local| local.comes_back())
            .ok_or(Error::NotFound)?;
        Ok(local
            .entry
            .program
            .as_deref()
            .and_then(crate::agents::Agent::named)
            .map(|agent| RunningAgent {
                agent,
                account_folder: local.account_folder.clone(),
                settings: local.entry.program_settings.clone(),
                pending: local.entry.program_pending.clone(),
            }))
    }

    pub(super) fn begin_creation(
        &mut self,
        command: Command,
        like: Option<RunningAgent>,
        screen: Option<PathBuf>,
        quiet_settings: Option<PathBuf>,
        files: Option<Uuid>,
        chat: Option<crate::agents::Agent>,
    ) -> Result<Uuid> {
        self.room_for_terminal()?;
        let id = Uuid::now_v7();
        let files = files.unwrap_or(id);
        let folder = crate::terminal::files_root(&self.config.data_root).join(files.to_string());
        let config = self.config.clone();
        let changes = self.changes.clone();
        let launcher = Arc::clone(&self.launcher);
        let services = self.services.clone();
        let room = self.links.room(id, folder.clone());
        let cleanup = self.cleanup.clone();
        let look = self.look.watch();
        self.postpone_restart();
        self.creating.insert(id, command.clone());
        self.spawn(async move {
            let result = create_session(
                id,
                cleanup,
                config,
                services,
                room,
                look,
                &launcher,
                &command,
                like,
                Restored {
                    screen,
                    quiet_settings,
                    chat,
                },
                folder,
                changes,
            )
            .await;
            Completion::Created { id, result }
        });
        Ok(id)
    }

    pub(super) fn created(&mut self, id: Uuid, result: Result<StartedSession>, current: bool) {
        let Some(command) = self.creating.remove(&id) else {
            return;
        };
        let restored = self.restore.starting.get(&id);
        let result = if current || restored.is_some() {
            result
        } else {
            Err(Error::Stale)
        };
        if let (Some(saved), Err(error)) = (restored, &result) {
            tracing::warn!(%error, name = %saved.name, "a terminal did not come back");
        }
        match result {
            Ok(mut started) => {
                let Some(terminal) = started.terminal.take() else {
                    return;
                };
                let Command::CreateSession {
                    request_id,
                    name,
                    project_id,
                    ..
                } = &command
                else {
                    terminal.cancel();
                    return;
                };
                if terminal.is_closed() {
                    self.error(
                        &command,
                        &Error::Text(text!("The process exited before its terminal was ready.")),
                    );
                    return;
                }
                let restored = self.restore.starting.remove(&id);
                let unfinished = restored
                    .as_ref()
                    .and_then(|saved| self.restore.unfinished(saved));
                let entry = SessionEntry {
                    repository: started.repository_dir.is_some(),
                    repository_dir: started
                        .repository_dir
                        .as_ref()
                        .map(|folder| folder.to_string_lossy().into_owned()),
                    project_id: project_id.clone(),
                    restored_from: restored.as_ref().map(|saved| saved.id.to_string()),
                    ..SessionEntry::started(
                        id,
                        terminal.incarnation_id,
                        name.clone(),
                        &started.directory,
                        self.scope.user.clone(),
                        self.look.now(),
                    )
                };
                if started.opens_chat {
                    self.faces.start_chat(&entry.id);
                }
                let created = json!({"type":"session.result", "requestId":request_id, "sessionId":id, "operation":"session.create"});
                if restored.is_none()
                    && let Some(folder) = &entry.working_dir
                {
                    self.recent.remember(folder);
                }
                let files = restored
                    .as_ref()
                    .map_or(id, |saved| saved.files.unwrap_or(saved.id));
                let folder =
                    crate::terminal::files_root(&self.config.data_root).join(files.to_string());
                let (kept, wanted) = restored.map_or((None, None), |saved| {
                    let kept = saved
                        .worktree
                        .filter(|tree| started.directory.starts_with(&tree.path));
                    terminal.canvas.restore(
                        crate::canvas::SavedCanvas {
                            paths: saved.canvas,
                            preferred: saved.canvas_pick,
                            browser: saved.browser,
                            screen: saved.screen,
                        },
                        saved.id,
                    );
                    (kept, saved.sharing)
                });
                let branch = started
                    .worktree
                    .take()
                    .or(kept)
                    .map(|tree| super::branch::Branch::new(tree, &folder));
                self.local.insert(
                    id,
                    Local {
                        terminal,
                        entry,
                        creation: command,
                        published: false,
                        project_sequence: 0,
                        branch,
                        wanted,
                        conversation: super::restore::Conversation::default(),
                        changed: crate::agents::AgentSettings::default(),
                        runs: None,
                        account_folder: None,
                        marked: tokio::sync::watch::channel(None).0,
                        files: (files, folder),
                    },
                );
                match unfinished {
                    Some(super::restore::Unfinished::Continue) => {
                        match self.local[&id].terminal.await_resume() {
                            Ok(token) => self.restart.continue_when_ready(id, token),
                            Err(_) => self.offer_continue(id),
                        }
                    }
                    Some(super::restore::Unfinished::Offer) => self.offer_continue(id),
                    None => {}
                }
                self.count_branch(id);
                self.apply_wanted();
                self.publish_catalog();
                self.emit(created);
                self.publish_locals();
            }
            Err(error) => self.error(&command, &error),
        }
    }
}
