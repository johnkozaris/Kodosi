//! What a person does in a project.

use super::*;
use crate::{
    network::Answered,
    projects::{Issue, Message, Repository, Task, TaskChange, providers},
};

/// The item that an action is about, and the place of what it wrote.
#[derive(Default)]
struct Acted {
    item: Option<String>,
    written: Option<u64>,
}

impl Acted {
    fn nothing_new(item: String) -> Self {
        Self {
            item: Some(item),
            written: None,
        }
    }
}

impl BackendClient {
    /// New items get the id of the request.
    pub(in super::super) async fn act_in_project(
        &self,
        project: Uuid,
        request: &str,
        action: Action,
    ) -> Result<Done> {
        let credentials = self.credentials()?;
        self.refresh_project_keys(&credentials, project, None)
            .await?;
        let loaded = credentials.projects().await?.sequence(project).is_some();
        let refreshed = !(loaded && matches!(action, Action::Post { .. }))
            && self.sync_project(&credentials, project, None).await?;
        let seen = credentials.projects().await?.view(project)?;
        #[cfg(feature = "host")]
        if matches!(action, Action::Read { before: None }) {
            self.sync_linked_issues(&credentials, project, &seen).await;
        }
        let client = &self.inner.http.client;
        let write = async |id: &str, expected, payload| {
            let item = named(id)?;
            let written = self
                .project_write(&credentials, project, item, expected, &payload)
                .await?;
            Ok::<_, Error>(Acted {
                item: Some(item.to_string()),
                written: Some(written),
            })
        };
        let acted = match action {
            Action::Read { before: None } => Acted::default(),
            Action::Read {
                before: Some(before),
            } => {
                return self
                    .read_older(&credentials, project, before, refreshed)
                    .await;
            }
            Action::Post {
                text,
                terminal_id,
                agent,
            } => {
                let author_name = credentials.display_name.clone();
                let message = Payload::Message {
                    text,
                    author_name,
                    agent,
                    terminal_id,
                };
                write(request, 0, message).await?
            }
            Action::DeleteMessage { message_id } => {
                let cache = credentials.projects().await?;
                let kept = cache.message(project, &message_id).cloned();
                drop(cache);
                if kept.as_ref().is_some_and(|message| message.deleted) {
                    Acted::nothing_new(message_id)
                } else {
                    let agent = kept.and_then(|message| message.agent);
                    write(&message_id, 1, Payload::DeletedMessage { agent }).await?
                }
            }
            Action::ClearConversation => {
                let position = credentials.projects().await?.sequence(project);
                let body = json!({"position":position.unwrap_or_default()});
                let path = format!("api/projects/{project}/cleared");
                credentials.device().tell(Method::PUT, &path, body).await?;
                self.sync_project(&credentials, project, None).await?;
                Acted::default()
            }
            Action::CreateTask {
                title,
                description,
                mut repository_ids,
                terminal_id,
                issue_repository_id,
            } => {
                let mut linked = None;
                if let Some(id) = issue_repository_id {
                    let repository = repository(&seen, &id)?;
                    let issue =
                        providers::create_issue(client, repository, &title, &description).await?;
                    linked = Some((repository, issue));
                    if !repository_ids.contains(&id) {
                        repository_ids.insert(0, id);
                    }
                }
                let mut task = new_task(request, title, description, repository_ids);
                task.terminal_id = terminal_id;
                if let Some((repository, issue)) = linked {
                    apply_linked_issue(&mut task, repository, issue);
                }
                write(request, 0, Payload::Task { task }).await?
            }
            Action::TaskFromMessage { position } => {
                let message = self.message_at(&credentials, project, position).await?;
                let (title, description) = message.as_task();
                let task = new_task(request, title, description, Vec::new());
                write(request, 0, Payload::Task { task }).await?
            }
            Action::UpdateTask {
                task_id,
                change,
                note,
                terminal_id,
            } => {
                let mut task = seen
                    .tasks
                    .iter()
                    .find(|task| task.id == task_id)
                    .cloned()
                    .ok_or_else(|| Error::Text(text!("This task is unavailable.")))?;
                match change {
                    TaskChange::Claim => {
                        let sessions = &credentials.account.state().sessions;
                        let live = |id: &str| named(id).is_ok_and(|id| sessions.contains_key(&id));
                        let name = credentials.display_name.clone();
                        task.claim(&credentials.user_id, name, terminal_id, live)
                            .map_err(Error::Text)?;
                    }
                    TaskChange::Release => {
                        task.assigned_to = None;
                        task.assigned_name = None;
                        task.terminal_id = None;
                    }
                    TaskChange::Close => task.closed = true,
                    TaskChange::Reopen => task.closed = false,
                }
                if note.is_some() {
                    task.note = note;
                }
                if let Some(issue) = &task.issue {
                    let repository = seen
                        .repositories
                        .iter()
                        .find(|repo| repo.id == issue.repository_id)
                        .ok_or_else(|| {
                            Error::Text(text!("The task's repository is unavailable."))
                        })?;
                    let updated =
                        providers::update_issue(client, repository, issue.number, change).await?;
                    apply_linked_issue(&mut task, repository, updated);
                }
                write(&task_id, task.version, Payload::Task { task }).await?
            }
            Action::AddRepository { url, provider } => {
                let mut repository = providers::repository(&url, provider.as_deref())?;
                let same = |known: &&Repository| known.url.eq_ignore_ascii_case(&repository.url);
                if let Some(existing) = seen.repositories.iter().find(same) {
                    Acted::nothing_new(existing.id.clone())
                } else {
                    repository.id = named(request)?.to_string();
                    write(request, 0, Payload::Repository { repository }).await?
                }
            }
            Action::Issues { repository_id } => {
                let repository = repository(&seen, &repository_id)?;
                let issues = Some(providers::issues(client, repository, None).await?);
                return Ok(Done::with(Reply::Acted {
                    item_id: None,
                    issues,
                    content: None,
                }));
            }
            Action::ImportIssue {
                repository_id,
                number,
            } => {
                let repository = repository(&seen, &repository_id)?;
                let issue = providers::issues(client, repository, Some(number))
                    .await?
                    .into_iter()
                    .next()
                    .ok_or_else(|| Error::Text(text!("This issue is unavailable.")))?;
                let same = |task: &&Task| {
                    let linked = task.issue.as_ref();
                    linked.is_some_and(|linked| linked.url == issue.url)
                };
                if let Some(existing) = seen.tasks.iter().find(same) {
                    Acted::nothing_new(existing.id.clone())
                } else {
                    let mut task =
                        new_task(request, String::new(), String::new(), vec![repository_id]);
                    apply_linked_issue(&mut task, repository, issue);
                    write(request, 0, Payload::Task { task }).await?
                }
            }
        };
        if acted.written.is_some() {
            self.sync_project(&credentials, project, acted.written)
                .await?;
        }
        let shown = content::project_shown(&credentials, project).await?;
        let answer = acted.item.map_or(Answered::Done, |item| {
            Answered::With(Reply::Acted {
                item_id: Some(item),
                issues: None,
                content: None,
            })
        });
        Ok(Done {
            events: vec![shown.into()],
            answer,
        })
    }

    /// The message can stand on an older page that only the app holds.
    async fn message_at(
        &self,
        credentials: &Credentials,
        project: Uuid,
        position: u64,
    ) -> Result<Message> {
        let kept = credentials.projects().await?.message_at(project, position);
        let message = match kept {
            Some(message) => Some(message),
            None => {
                let before = position.saturating_add(1);
                let page = self.older_messages(credentials, project, before).await?;
                let mut messages = page.messages.into_iter();
                messages.find(|message| message.position == position)
            }
        };
        message
            .filter(|message| !message.deleted)
            .ok_or_else(|| Error::Text(text!("This message is unavailable.")))
    }

    /// Reads messages from before those that a person sees. `refreshed` says that the project
    /// itself has news too.
    async fn read_older(
        &self,
        credentials: &Credentials,
        project: Uuid,
        before: u64,
        refreshed: bool,
    ) -> Result<Done> {
        // A slow history read can overlap another sync or a departure. Build the
        // live snapshot from the current cache only once that read has settled.
        let page = self.older_messages(credentials, project, before).await;
        let mut events = Vec::new();
        if refreshed {
            let shown = content::project_shown(credentials, project).await?;
            if page.is_err() {
                self.emit_as(credentials, shown);
            } else {
                events.push(shown.into());
            }
        }
        let answer = Answered::With(Reply::Acted {
            item_id: None,
            issues: None,
            content: Some(page?),
        });
        Ok(Done { events, answer })
    }
}

fn repository<'a>(seen: &'a Snapshot, id: &str) -> Result<&'a Repository> {
    seen.repositories
        .iter()
        .find(|repository| repository.id == id)
        .ok_or_else(|| Error::Text(text!("This repository is unavailable.")))
}

fn new_task(id: &str, title: String, description: String, repository_ids: Vec<String>) -> Task {
    Task {
        id: id.to_owned(),
        version: 1,
        title,
        description,
        closed: false,
        assigned_to: None,
        assigned_name: None,
        terminal_id: None,
        repository_ids,
        note: None,
        issue: None,
    }
}

pub(super) fn apply_linked_issue(task: &mut Task, repository: &Repository, issue: Issue) {
    task.title.clone_from(&issue.title);
    task.description.clone_from(&issue.body);
    task.closed = issue.closed;
    task.assigned_name = (!issue.assignees.is_empty()).then(|| issue.assignees.join(", "));
    task.assigned_to = issue
        .assignees
        .first()
        .map(|login| format!("{}:{}:{login}", repository.provider, repository.host));
    task.issue = Some(issue);
}
