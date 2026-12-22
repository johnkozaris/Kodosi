//! Installs the agents of this computer and brings them up to date.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use futures_util::future::join_all;
use tokio::time::timeout;

use super::{
    Agent, AgentTask, AgentTaskKind, AgentTaskStatus, AgentTasksReply, AgentUpdateInfo,
    AgentUpdatesReply, Launcher,
    shell::{self, Facts, quiet_command},
};

mod commands;
mod failure;
mod setup;
mod versions;

use commands::{CommandSpec, Route};
use failure::{Failure, failure, failure_text, not_on_path, read_tail};
pub(super) use versions::{
    Current, is_higher, major_of, newest_release, package_version, page, version_in,
};

const NEWEST_LIFE: Duration = Duration::from_mins(30);
const PROBE_RETRY: Duration = Duration::from_mins(1);
const TASK_TIMEOUT: Duration = Duration::from_mins(5);
const TASK_WAIT: Duration = Duration::from_secs(12);

/// The installs and updates since the host started, the last one of each agent.
#[derive(Default)]
pub(super) struct Tasks {
    revision: u64,
    tasks: HashMap<Agent, AgentTask>,
}

impl Tasks {
    fn runs(&self, agent: Agent) -> bool {
        let task = self.tasks.get(&agent);
        task.is_some_and(|task| task.status == AgentTaskStatus::Running)
    }

    fn reply(&self) -> AgentTasksReply {
        let tasks = Agent::ALL
            .into_iter()
            .filter_map(|agent| self.tasks.get(&agent));
        AgentTasksReply {
            revision: self.revision,
            tasks: tasks.cloned().collect(),
        }
    }
}

/// The file of a program. Another one, or another state of it, can give other answers.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Program {
    file: PathBuf,
    changed: Option<SystemTime>,
    bytes: u64,
    package_changed: Option<SystemTime>,
}

impl Program {
    fn of(found: &Path, home: &Path, agent: Agent) -> Self {
        let file = kodosi_os::fs::canonicalize(found).unwrap_or_else(|_| found.to_owned());
        let facts = std::fs::metadata(&file).ok();
        let packages = (agent == Agent::Copilot).then(|| home.join(".copilot/pkg"));
        let packages = packages.and_then(|folder| std::fs::metadata(folder).ok());
        Self {
            changed: facts.as_ref().and_then(|facts| facts.modified().ok()),
            bytes: facts.map_or(0, |facts| facts.len()),
            package_changed: packages.and_then(|facts| facts.modified().ok()),
            file,
        }
    }
}

impl Launcher {
    /// What an agent prints for one argument, such as its version. It is asked again when its
    /// program changed. Copilot's program starts another one, so its answer never lasts.
    pub(super) async fn answer(
        &self,
        facts: &Facts,
        agent: Agent,
        argument: &'static str,
    ) -> Option<String> {
        let found = facts.executable(agent.program())?;
        let by = Program::of(&found, &self.home, agent);
        let reading = async {
            let text = facts.run(&found, &[argument]).await;
            (by.clone(), text.filter(|text| !text.trim().is_empty()))
        };
        let lasts = |text: &Option<String>| agent != Agent::Copilot && text.is_some();
        let kept = self.answers.of((agent, argument));
        let (_, text) = kept
            .get(
                |at, (program, text)| *program == by && (lasts(text) || at.elapsed() < PROBE_RETRY),
                reading,
            )
            .await;
        text
    }

    pub(super) async fn installed_version(&self, facts: &Facts, agent: Agent) -> Option<String> {
        let text = self.answer(facts, agent, "--version").await?;
        (agent.known().version_in)(&text)
    }

    async fn current(&self, facts: &Facts, agent: Agent) -> Current {
        let program = facts.executable(agent.program());
        Current {
            version: self.installed_version(facts, agent).await,
            route: program.map_or(Route::Native, |program| Route::of(&program)),
            channel: versions::channel(&self.home, agent),
        }
    }

    async fn newest(&self, agent: Agent, now: &Current, asked: bool) -> Option<String> {
        let since = Instant::now();
        let reading = async {
            let version = versions::newest(agent, now).await;
            (now.clone(), version)
        };
        let kept = self.newest.of(agent);
        let (_, version) = kept
            .get(
                |at, (before, _)| {
                    before == now
                        && if asked {
                            at >= since
                        } else {
                            at.elapsed() < NEWEST_LIFE
                        }
                },
                reading,
            )
            .await;
        version
    }

    pub async fn agent_updates(&self, asked: bool) -> AgentUpdatesReply {
        let revision = self.tasks.borrow().revision;
        if asked {
            self.answers.keep_only(|_| false);
        }
        let facts = &shell::facts(&self.shell, asked).await;
        let checked = join_all(Agent::ALL.into_iter().map(|agent| async move {
            let now = self.current(facts, agent).await;
            let latest_version = if facts.has(agent.program()) {
                self.newest(agent, &now, asked).await
            } else {
                None
            };
            let versions = now.version.as_deref().zip(latest_version.as_deref());
            AgentUpdateInfo {
                agent,
                update_available: versions
                    .is_some_and(|(now, newest)| (agent.known().is_newer)(now, newest)),
                can_update: facts.executable(agent.program()).is_some(),
                installed_version: now.version,
                latest_version,
            }
        }))
        .await;
        self.forget_resolved(revision, &checked);
        AgentUpdatesReply { agents: checked }
    }

    /// Takes a failure off the list once the agent is there and up to date by another way.
    fn forget_resolved(&self, revision: u64, checked: &[AgentUpdateInfo]) {
        self.tasks.send_if_modified(|store| {
            let listed = store.tasks.len();
            // A check that started before the latest task cannot clear its failure.
            if store.revision == revision {
                store.tasks.retain(|agent, task| {
                    let now = checked.iter().find(|update| update.agent == *agent);
                    let resolved = now.is_some_and(|now| {
                        let up_to_date = now.latest_version.is_some() && !now.update_available;
                        now.installed_version.is_some()
                            && (task.kind == AgentTaskKind::Install || up_to_date)
                    });
                    task.status != AgentTaskStatus::Failed || !resolved
                });
            }
            let changed = store.tasks.len() != listed;
            store.revision += u64::from(changed);
            changed
        });
    }

    pub fn installs(&self) -> bool {
        let store = self.tasks.borrow();
        Agent::ALL.into_iter().any(|agent| store.runs(agent))
    }

    pub async fn agent_tasks(&self, after: Option<u64>) -> AgentTasksReply {
        let mut tasks = self.tasks.subscribe();
        if after == Some(tasks.borrow_and_update().revision) {
            drop(timeout(TASK_WAIT, tasks.changed()).await);
        }
        self.tasks.borrow().reply()
    }

    /// Installs or updates an agent beside the caller, unless Kodosi is at it already.
    pub fn change_agent(self: &Arc<Self>, agent: Agent, kind: AgentTaskKind) -> AgentTasksReply {
        let note = move |launcher: &Self, status, failure: Option<Failure>| {
            launcher.tasks.send_if_modified(|store| {
                let starts = status == AgentTaskStatus::Running;
                if starts && store.runs(agent) {
                    return false;
                }
                let (message, command) = failure.map_or((None, None), |failure| {
                    (Some(failure.message), failure.typed)
                });
                let task = AgentTask {
                    agent,
                    kind,
                    status,
                    message,
                    command,
                };
                store.tasks.insert(agent, task);
                store.revision += 1;
                true
            })
        };
        if note(self, AgentTaskStatus::Running, None) {
            let launcher = Arc::clone(self);
            tokio::spawn(async move {
                match launcher.carry_out(agent, kind).await {
                    Ok(()) => note(&launcher, AgentTaskStatus::Done, None),
                    Err(failure) => note(&launcher, AgentTaskStatus::Failed, Some(failure)),
                };
            });
        }
        self.tasks.borrow().reply()
    }

    async fn carry_out(&self, agent: Agent, kind: AgentTaskKind) -> Result<(), Failure> {
        let facts = shell::facts(&self.shell, true).await;
        let now = match kind {
            AgentTaskKind::Install => None,
            AgentTaskKind::Update => Some(self.current(&facts, agent).await),
        };
        let spec = match &now {
            None => commands::install(agent, &self.home, &facts).await?,
            Some(now) => commands::update(agent, &self.home, &facts, now).await?,
        };
        self.run(agent, kind, &facts, &spec).await?;

        self.answers.keep_only(|(of, _)| *of != agent);
        self.models.keep_only(|of| *of != agent);
        self.catalog.get(|_, _| false, self.discover()).await;
        let facts = shell::facts(&self.shell, false).await;
        let runs = self.answer(&facts, agent, "--version").await;
        let version = runs.as_deref().and_then(agent.known().version_in);
        let worked = match now {
            None => runs.is_some(),
            Some(before) if before.version.is_none() => runs.is_some(),
            // It stayed at the newest version that there is.
            Some(before) if version == before.version => {
                let newest = self.newest.of(agent).last();
                newest.is_some_and(|(at, (of, newest))| {
                    of == before && newest == version && at.elapsed() < NEWEST_LIFE
                })
            }
            Some(before) => {
                let versions = before.version.zip(version);
                versions.is_some_and(|(before, now)| (agent.known().is_newer)(&before, &now))
            }
        };
        if worked {
            return Ok(());
        }
        let gone = facts.executable(agent.program()).is_none();
        Err(Failure {
            message: if kind == AgentTaskKind::Install && gone {
                not_on_path(agent, &self.home)
            } else {
                failure_text(agent, kind)
            },
            typed: Some(spec.typed),
        })
    }

    async fn run(
        &self,
        agent: Agent,
        kind: AgentTaskKind,
        facts: &Facts,
        spec: &CommandSpec,
    ) -> Result<(), Failure> {
        let mut command = quiet_command(&spec.program, facts.path.as_deref());
        command
            .args(&spec.args)
            .current_dir(&self.home)
            .env("NONINTERACTIVE", "1")
            .envs(spec.env.iter().map(|(name, value)| (name, value)))
            .stderr(std::process::Stdio::piped());
        let mut helper = kodosi_os::process::spawn_helper(&mut command).map_err(|error| {
            tracing::warn!(%error, agent = agent.name(), ?kind, "failed to spawn agent task");
            failure_text(agent, kind)
        })?;
        let (stdout, stderr) = (helper.child.stdout.take(), helper.child.stderr.take());
        let ended = timeout(TASK_TIMEOUT, async {
            let (out, err) = tokio::join!(read_tail(stdout), read_tail(stderr));
            (out, err, helper.wait().await)
        });
        let Ok((out, err, status)) = ended.await else {
            tracing::warn!(agent = agent.name(), ?kind, "agent task timed out");
            let agent = agent.label();
            return Err(Failure {
                message: match kind {
                    AgentTaskKind::Install => {
                        text!("Installing {agent} took too long.", agent = agent)
                    }
                    AgentTaskKind::Update => {
                        text!("Updating {agent} took too long.", agent = agent)
                    }
                },
                typed: Some(spec.typed.clone()),
            });
        };
        let status = status.map_err(|error| {
            tracing::warn!(%error, agent = agent.name(), ?kind, "agent task wait failed");
            failure_text(agent, kind)
        })?;
        if status.success() {
            return Ok(());
        }
        tracing::warn!(
            agent = agent.name(),
            ?kind,
            code = ?status.code(),
            stderr = %err.trim(),
            stdout = %out.trim(),
            "agent task failed"
        );
        Err(failure(agent, kind, &err, &out, spec.typed.clone()))
    }
}
