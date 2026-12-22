mod commands;
mod failure;
mod setup;
mod versions;

use commands::{InstallRoute, detect_route, install_spec, update_spec};
use failure::{Failure, failure, failure_text, installed_not_on_path_note, read_tail};
pub(super) use versions::major_of;
use versions::{CopilotSource, Newest, UpdateSource, is_newer, parse_version, read_newest};

use std::{
    cmp::Ordering,
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use futures_util::future::join_all;
use reqwest::{Client, redirect::Policy};
use semver::Version;
use tokio::{
    io::AsyncReadExt as _,
    sync::{Mutex as AsyncMutex, watch},
};

use super::{
    Agent, AgentTask, AgentTaskKind, AgentTaskStatus, AgentTasksReply, AgentUpdateInfo,
    AgentUpdatesReply, Launcher, accounts, models, shell::Facts,
};
use crate::text::{Text, without_escapes};

const NEWEST_LIFE: Duration = Duration::from_mins(30);
const PROBE_RETRY: Duration = Duration::from_mins(1);
const TASK_TIMEOUT: Duration = Duration::from_mins(5);
const TASK_WAIT: Duration = Duration::from_secs(12);
const HTTP_TIMEOUT: Duration = Duration::from_secs(8);

struct Answer {
    by: Program,
    at: Instant,
    text: Option<String>,
}

#[derive(PartialEq, Eq)]
struct Program {
    file: PathBuf,
    changed: Option<SystemTime>,
    bytes: u64,
    package_changed: Option<SystemTime>,
}

impl Program {
    fn of(found: &Path, home: &Path, agent: Agent) -> Self {
        let file = std::fs::canonicalize(found).unwrap_or_else(|_| found.to_owned());
        let facts = std::fs::metadata(&file).ok();
        Self {
            changed: facts.as_ref().and_then(|facts| facts.modified().ok()),
            bytes: facts.as_ref().map_or(0, std::fs::Metadata::len),
            package_changed: (agent == Agent::Copilot)
                .then(|| {
                    std::fs::metadata(home.join(".copilot").join("pkg"))
                        .ok()?
                        .modified()
                        .ok()
                })
                .flatten(),
            file,
        }
    }
}

#[derive(Default)]
struct TaskStore {
    revision: u64,
    tasks: HashMap<Agent, AgentTask>,
}

struct Completed {
    command: String,
    previous: Option<String>,
}

type Slot<T> = Arc<AsyncMutex<Option<T>>>;

#[derive(Default)]
pub(super) struct AgentManager {
    tasks: watch::Sender<TaskStore>,
    answers: Mutex<HashMap<(Agent, &'static str), Slot<Answer>>>,
    newest: Mutex<HashMap<Agent, Slot<Newest>>>,
    web: OnceLock<Option<Client>>,
}

impl AgentManager {
    fn answers(&self) -> MutexGuard<'_, HashMap<(Agent, &'static str), Slot<Answer>>> {
        self.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn latest_for(&self, agent: Agent) -> Slot<Newest> {
        self.newest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(agent)
            .or_default()
            .clone()
    }

    fn web(&self) -> Option<&Client> {
        self.web
            .get_or_init(|| {
                Client::builder()
                    .timeout(HTTP_TIMEOUT)
                    .connect_timeout(Duration::from_secs(5))
                    .redirect(Policy::limited(5))
                    .user_agent(format!("Kodosi/{}", crate::PRODUCT_VERSION))
                    .build()
                    .ok()
            })
            .as_ref()
    }

    fn set_task(&self, task: AgentTask) -> bool {
        self.tasks.send_if_modified(|store| {
            if task.status == AgentTaskStatus::Running
                && store
                    .tasks
                    .get(&task.agent)
                    .is_some_and(|previous| previous.status == AgentTaskStatus::Running)
            {
                return false;
            }
            store.tasks.insert(task.agent, task);
            store.revision += 1;
            true
        })
    }

    fn snapshot(&self) -> AgentTasksReply {
        let store = self.tasks.borrow();
        AgentTasksReply {
            revision: store.revision,
            tasks: Agent::ALL
                .into_iter()
                .filter_map(|agent| store.tasks.get(&agent).cloned())
                .collect(),
        }
    }

    pub(super) fn works(&self) -> bool {
        self.tasks
            .borrow()
            .tasks
            .values()
            .any(|task| task.status == AgentTaskStatus::Running)
    }

    pub(super) async fn wait_tasks(&self, after: Option<u64>) -> AgentTasksReply {
        let mut rx = self.tasks.subscribe();
        let current = rx.borrow_and_update().revision;
        if after == Some(current) {
            drop(tokio::time::timeout(TASK_WAIT, rx.changed()).await);
        }
        self.snapshot()
    }

    pub(super) async fn answer(
        &self,
        home: &Path,
        facts: &Facts,
        agent: Agent,
        argument: &'static str,
    ) -> Option<String> {
        let slot = self.answers().entry((agent, argument)).or_default().clone();
        let mut current = slot.lock().await;
        let found = facts.executable(agent.program())?;
        let by = Program::of(&found, home, agent);
        if let Some(answer) = current.as_ref()
            && answer.by == by
            && ((agent != Agent::Copilot && answer.text.is_some())
                || answer.at.elapsed() < PROBE_RETRY)
        {
            return answer.text.clone();
        }
        let text = models::run(facts, Some(&found), &[argument])
            .await
            .filter(|text| !text.trim().is_empty());
        *current = Some(Answer {
            by,
            at: Instant::now(),
            text: text.clone(),
        });
        text
    }

    pub(super) async fn installed_version(
        &self,
        home: &Path,
        facts: &Facts,
        agent: Agent,
    ) -> Option<String> {
        self.answer(home, facts, agent, "--version")
            .await
            .and_then(|text| parse_version(agent, &text))
    }

    async fn newest(
        &self,
        home: &Path,
        agent: Agent,
        installed: Option<&str>,
        program: Option<&Path>,
        asked: bool,
    ) -> Option<String> {
        let requested = Instant::now();
        let slot = self.latest_for(agent);
        let mut current = slot.lock().await;
        let source = UpdateSource::for_program(agent, program, home, installed);
        if let Some(newest) = current.as_ref()
            && (!asked || newest.at >= requested)
            && newest.applies(source)
            && newest.installed.as_deref() == installed
        {
            return newest.version.clone();
        }
        let version = read_newest(self.web()?, source, installed).await;
        *current = Some(Newest {
            at: Instant::now(),
            source,
            installed: installed.map(str::to_owned),
            version: version.clone(),
        });
        version
    }

    pub(super) async fn check_updates(
        &self,
        home: &Path,
        shell: &Path,
        asked: bool,
    ) -> AgentUpdatesReply {
        let revision = self.tasks.borrow().revision;
        if asked {
            self.answers().clear();
        }
        let facts = &super::shell::facts(shell, asked).await;
        let checked = join_all(Agent::ALL.into_iter().map(|agent| async move {
            let program = facts.executable(agent.program());
            let installed = program.is_some() || facts.defines(agent.program());
            let installed_version = self.installed_version(home, facts, agent).await;
            let latest_version = if installed {
                self.newest(
                    home,
                    agent,
                    installed_version.as_deref(),
                    program.as_deref(),
                    asked,
                )
                .await
            } else {
                None
            };
            let update = AgentUpdateInfo {
                agent,
                update_available: matches!(
                    (&installed_version, &latest_version),
                    (Some(installed), Some(newest)) if is_newer(agent, installed, newest)
                ),
                installed_version,
                latest_version,
                can_update: program.is_some(),
            };
            (installed, update)
        }))
        .await;
        self.forget_resolved(revision, &checked);
        AgentUpdatesReply {
            agents: checked.into_iter().map(|(_, update)| update).collect(),
        }
    }

    fn forget_resolved(&self, revision: u64, checked: &[(bool, AgentUpdateInfo)]) {
        self.tasks.send_if_modified(|store| {
            // A check started before the latest task cannot clear its failure.
            if store.revision != revision {
                return false;
            }
            let listed = store.tasks.len();
            for (installed, update) in checked {
                let resolved = store.tasks.get(&update.agent).is_some_and(|task| {
                    task.status == AgentTaskStatus::Failed
                        && match task.kind {
                            AgentTaskKind::Install => {
                                *installed && update.installed_version.is_some()
                            }
                            AgentTaskKind::Update => {
                                update.installed_version.is_some()
                                    && update.latest_version.is_some()
                                    && !update.update_available
                            }
                        }
                });
                if resolved {
                    store.tasks.remove(&update.agent);
                }
            }
            if store.tasks.len() == listed {
                return false;
            }
            store.revision += 1;
            true
        });
    }

    pub(super) fn start_task(
        launcher: &Arc<Launcher>,
        agent: Agent,
        kind: AgentTaskKind,
    ) -> AgentTasksReply {
        let start = launcher.manager.set_task(AgentTask {
            agent,
            kind,
            status: AgentTaskStatus::Running,
            message: None,
            command: None,
        });
        let reply = launcher.manager.snapshot();
        if !start {
            return reply;
        }
        let launcher = Arc::clone(launcher);
        tokio::spawn(async move {
            let manager = &launcher.manager;
            let (shell, home) = launcher.provider_paths();
            let outcome = match manager.run(home, shell, agent, kind).await {
                Ok(completed) => manager.settle(&launcher, agent, kind, completed).await,
                Err(failure) => Err(failure),
            };
            manager.finish(agent, kind, outcome.err());
        });
        reply
    }

    async fn settle(
        &self,
        launcher: &Launcher,
        agent: Agent,
        kind: AgentTaskKind,
        completed: Completed,
    ) -> Result<(), Failure> {
        self.answers().retain(|(of, _), _| *of != agent);
        launcher.after_install(agent).await;
        let (shell, home) = launcher.provider_paths();
        let facts = super::shell::facts(shell, false).await;
        let version = self.answer(home, &facts, agent, "--version").await;
        let installed = match (version, completed.previous) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(version), Some(previous)) => {
                let now = parse_version(agent, &version);
                if now.as_ref() == Some(&previous) {
                    let program = facts.executable(agent.program());
                    let source =
                        UpdateSource::for_program(agent, program.as_deref(), home, Some(&previous));
                    self.latest_for(agent)
                        .lock()
                        .await
                        .as_ref()
                        .is_some_and(|release| release.applies(source) && release.version == now)
                } else {
                    now.is_some_and(|now| is_newer(agent, &previous, &now))
                }
            }
        };
        if installed {
            return Ok(());
        }
        let message =
            if kind == AgentTaskKind::Install && facts.executable(agent.program()).is_none() {
                installed_not_on_path_note(agent, home)
            } else {
                failure_text(agent, kind)
            };
        Err(Failure {
            message,
            typed: Some(completed.command),
        })
    }

    fn finish(&self, agent: Agent, kind: AgentTaskKind, failure: Option<Failure>) {
        let (status, message, command) = match failure {
            Some(failure) => (
                AgentTaskStatus::Failed,
                Some(failure.message),
                failure.typed,
            ),
            None => (AgentTaskStatus::Done, None, None),
        };
        self.set_task(AgentTask {
            agent,
            kind,
            status,
            message,
            command,
        });
    }

    async fn run(
        &self,
        home: &Path,
        shell: &Path,
        agent: Agent,
        kind: AgentTaskKind,
    ) -> Result<Completed, Failure> {
        let facts = super::shell::facts(shell, true).await;
        let (mut spec, previous) = match kind {
            AgentTaskKind::Install => (install_spec(agent, home, &facts)?, None),
            AgentTaskKind::Update => {
                let program = facts.executable(agent.program()).ok_or_else(|| {
                    text!(
                        "{agent} is not installed on this computer.",
                        agent = agent.label()
                    )
                })?;
                let installed = self.installed_version(home, &facts, agent).await;
                let spec = update_spec(agent, home, &facts, &program, installed.as_deref())?;
                (spec, installed)
            }
        };
        spec.prepare(&facts, agent).await?;
        let mut command = tokio::process::Command::new(&spec.program);
        command
            .args(&spec.args)
            .current_dir(home)
            .env("NO_COLOR", "1")
            .env("TERM", "dumb")
            .env("NONINTERACTIVE", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(path) = &facts.path {
            command.env("PATH", path);
        }
        for (key, value) in &spec.env {
            command.env(key, value);
        }
        let mut helper = kodosi_os::process::spawn_helper(&mut command).map_err(|error| {
            tracing::warn!(%error, agent = agent.name(), ?kind, "failed to spawn agent task");
            failure_text(agent, kind)
        })?;
        let stdout = helper.child.stdout.take();
        let stderr = helper.child.stderr.take();
        let ended = tokio::time::timeout(TASK_TIMEOUT, async {
            let (out, err) = tokio::join!(read_tail(stdout), read_tail(stderr));
            (out, err, helper.wait().await)
        })
        .await;
        let Ok((out, err, status)) = ended else {
            tracing::warn!(agent = agent.name(), ?kind, "agent task timed out");
            return Err(Failure {
                message: match kind {
                    AgentTaskKind::Install => {
                        text!("Installing {agent} took too long.", agent = agent.label())
                    }
                    AgentTaskKind::Update => {
                        text!("Updating {agent} took too long.", agent = agent.label())
                    }
                },
                typed: Some(spec.typed),
            });
        };
        match status {
            Ok(status) if status.success() => Ok(Completed {
                command: spec.typed,
                previous,
            }),
            Ok(status) => {
                let err = String::from_utf8_lossy(&err);
                let out = String::from_utf8_lossy(&out);
                tracing::warn!(
                    agent = agent.name(),
                    ?kind,
                    code = ?status.code(),
                    stderr = %err.trim(),
                    stdout = %out.trim(),
                    "agent task failed"
                );
                Err(failure(agent, kind, &err, &out, spec.typed))
            }
            Err(error) => {
                tracing::warn!(%error, agent = agent.name(), ?kind, "agent task wait failed");
                Err(failure_text(agent, kind).into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn an_update_requires_a_working_launcher_and_a_newer_version() {
        let home = tempfile::tempdir().unwrap();
        let root = kodosi_os::fs::canonicalize(home.path()).unwrap();
        let bin = root.join("node_modules");
        std::fs::create_dir(&bin).unwrap();
        let shell = root.join("sh");
        let write = kodosi_os::process::write_program;
        write(
            &shell,
            &format!(
                "#!/bin/sh\nprintf '\\036kodosi-agents\\npath\\t%s\\n\\036end\\n' '{}'\n",
                bin.display()
            ),
        )
        .unwrap();
        for agent in Agent::ALL {
            write(&bin.join(agent.program()), "#!/bin/sh\necho 1.0.0\n").unwrap();
        }
        write(
            &bin.join("npm"),
            r#"#!/bin/sh
if [ "$1" = config ]; then
    printf 'ignore-scripts=false\nallow-scripts=\nstrict-allow-scripts=false\n'
    exit 0
fi
printf '%s' "$*" > invocation
if [ ! -f attempted ]; then
    : > attempted
elif [ -f retry ]; then
    printf '#!/bin/sh\necho 2.0.0\n' > node_modules/claude
else
    printf '#!/bin/sh\nif [ "$1" = --version ]; then printf x >> "$0.calls"; fi\nexit 126\n' > node_modules/claude
fi
"#,
        )
        .unwrap();
        let launcher = Arc::new(Launcher::load(&root, &root, &shell));
        for (attempt, expected) in [
            AgentTaskStatus::Failed,
            AgentTaskStatus::Failed,
            AgentTaskStatus::Done,
        ]
        .into_iter()
        .enumerate()
        {
            let mut state = launcher.update_agent(Agent::Claude);
            while state.tasks[0].status == AgentTaskStatus::Running {
                state = launcher.agent_tasks(Some(state.revision)).await;
            }
            assert_eq!(state.tasks[0].status, expected);
            let args = std::fs::read_to_string(root.join("invocation")).unwrap();
            assert_eq!(
                args,
                "install -g @anthropic-ai/claude-code@latest --allow-scripts=@anthropic-ai/claude-code"
            );
            if expected == AgentTaskStatus::Failed {
                assert_eq!(
                    state.tasks[0].command.as_deref(),
                    Some(format!("npm {args}").as_str())
                );
            }
            if attempt == 1 {
                assert_eq!(std::fs::read(bin.join("claude.calls")).unwrap(), b"x");
                std::fs::write(root.join("retry"), b"").unwrap();
            }
        }
    }
}
