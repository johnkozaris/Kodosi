//! What a person does in a project.

use super::*;

impl BackendClient {
    pub(in super::super) async fn act_in_project(&self, args: &Value) -> Result<Vec<NetworkEvent>> {
        let credentials = self.credentials()?;
        let project = wire::id(args, "projectId")?;
        let request = wire::text(args, "requestId")?;
        let action: Action = serde_json::from_value(args["action"].clone())?;
        self.refresh_project_keys(&credentials, project, false, &mut Lookups::default())
            .await?;
        let before = match action {
            Action::Read { before } => before,
            _ => None,
        };
        let refreshed = if !matches!(action, Action::Post { .. })
            || self
                .inner
                .projects
                .lock()
                .await
                .sequence(&credentials, project)?
                .is_none()
        {
            self.sync_project(&credentials, project, None).await?
        } else {
            false
        };
        let snapshot = self.project_view(&credentials, project).await?;
        let mut written = None;
        if cfg!(feature = "host") && matches!(action, Action::Read { before: None }) {
            self.spawn_linked_issues_sync(&credentials, project, &snapshot)
                .await;
        }
        let name = self.identity().map_or_else(
            || credentials.user_id.clone(),
            |identity| identity.display_name,
        );
        let mut item_id = None;
        match action {
            Action::Read { .. } => {}
            Action::Post {
                text,
                terminal_id,
                agent,
            } => {
                let id =
                    Uuid::parse_str(request).map_err(|_| invalid("Invalid message identity."))?;
                written = Some(
                    self.project_write(
                        &credentials,
                        project,
                        id,
                        "message",
                        0,
                        &Payload::Message {
                            text,
                            terminal_id,
                            agent,
                            author_name: name,
                        },
                    )
                    .await?,
                );
                item_id = Some(id.to_string());
            }
            Action::DeleteMessage { message_id } => {
                let id = Uuid::parse_str(&message_id)
                    .map_err(|_| invalid("Invalid message identity."))?;
                let kept =
                    self.inner
                        .projects
                        .lock()
                        .await
                        .message(&credentials, project, &message_id)?;
                if !kept.as_ref().is_some_and(|message| message.deleted) {
                    let agent = kept.and_then(|message| message.agent);
                    written = Some(
                        self.project_write(
                            &credentials,
                            project,
                            id,
                            "message",
                            1,
                            &Payload::DeletedMessage { agent },
                        )
                        .await?,
                    );
                }
                item_id = Some(message_id);
            }
            Action::ClearConversation => {
                let position = self
                    .inner
                    .projects
                    .lock()
                    .await
                    .sequence(&credentials, project)?
                    .unwrap_or_default();
                let _cleared: Value = self
                    .inner
                    .http
                    .device(
                        Method::PUT,
                        &format!("api/projects/{project}/cleared"),
                        &credentials,
                        Some(json!({"position":position})),
                    )
                    .await?;
                self.sync_project(&credentials, project, None).await?;
            }
            Action::CreateTask {
                title,
                description,
                mut repository_ids,
                terminal_id,
                issue_repository_id,
            } => {
                let id = Uuid::parse_str(request).map_err(|_| invalid("Invalid task identity."))?;
                let created = match &issue_repository_id {
                    Some(repository_id) => {
                        let repository = snapshot
                            .repositories
                            .iter()
                            .find(|repo| &repo.id == repository_id)
                            .ok_or_else(|| Error::Text(text!("This repository is unavailable.")))?;
                        if !repository_ids.contains(repository_id) {
                            repository_ids.insert(0, repository_id.clone());
                        }
                        Some((
                            repository,
                            projects::providers::create_issue(
                                &self.inner.http.client,
                                repository,
                                &title,
                                &description,
                            )
                            .await?,
                        ))
                    }
                    None => None,
                };
                let mut task = projects::Task {
                    id: id.to_string(),
                    version: 1,
                    title,
                    description,
                    closed: false,
                    assigned_to: None,
                    assigned_name: None,
                    terminal_id,
                    repository_ids,
                    note: None,
                    issue: None,
                };
                if let Some((repository, issue)) = created {
                    Self::apply_linked_issue(&mut task, repository, issue);
                }
                written = Some(
                    self.project_write(
                        &credentials,
                        project,
                        id,
                        "task",
                        0,
                        &Payload::Task { task },
                    )
                    .await?,
                );
                item_id = Some(id.to_string());
            }
            Action::UpdateTask {
                task_id,
                change,
                note,
                terminal_id,
            } => {
                let mut task = snapshot
                    .tasks
                    .iter()
                    .find(|task| task.id == task_id)
                    .cloned()
                    .ok_or_else(|| Error::Text(text!("This task is unavailable.")))?;
                match change {
                    projects::TaskChange::Claim => {
                        let live = |id: &str| {
                            Uuid::parse_str(id).is_ok_and(|id| {
                                self.inner
                                    .sessions
                                    .lock()
                                    .is_ok_and(|sessions| sessions.contains_key(&id))
                            })
                        };
                        task.claim(&credentials.user_id, name, terminal_id, live)
                            .map_err(Error::Text)?;
                    }
                    projects::TaskChange::Release => {
                        task.assigned_to = None;
                        task.assigned_name = None;
                        task.terminal_id = None;
                    }
                    projects::TaskChange::Close => task.closed = true,
                    projects::TaskChange::Reopen => task.closed = false,
                }
                if let Some(note) = note {
                    task.note = Some(note);
                }
                self.update_linked_issue(&snapshot.repositories, &mut task, change)
                    .await?;
                let id =
                    Uuid::parse_str(&task_id).map_err(|_| invalid("Invalid task identity."))?;
                written = Some(
                    self.project_write(
                        &credentials,
                        project,
                        id,
                        "task",
                        task.version,
                        &Payload::Task { task },
                    )
                    .await?,
                );
                item_id = Some(task_id);
            }
            Action::AddRepository { url, provider } => {
                let mut repository = projects::providers::repository(&url, provider.as_deref())?;
                if let Some(existing) = snapshot
                    .repositories
                    .iter()
                    .find(|existing| existing.url.eq_ignore_ascii_case(&repository.url))
                {
                    item_id = Some(existing.id.clone());
                } else {
                    let id = Uuid::parse_str(request)
                        .map_err(|_| invalid("Invalid repository identity."))?;
                    repository.id = id.to_string();
                    written = Some(
                        self.project_write(
                            &credentials,
                            project,
                            id,
                            "repository",
                            0,
                            &Payload::Repository { repository },
                        )
                        .await?,
                    );
                    item_id = Some(id.to_string());
                }
            }
            Action::Issues { repository_id } => {
                let repository = snapshot
                    .repositories
                    .iter()
                    .find(|repo| repo.id == repository_id)
                    .ok_or_else(|| Error::Text(text!("This repository is unavailable.")))?;
                let issues =
                    projects::providers::issues(&self.inner.http.client, repository, None).await?;
                return Ok(vec![
                    json!({"type":"project.result","requestId":request,"operation":"project.act","projectId":project,"action":args["action"]["type"],"repositoryId":repository_id,"issues":issues}).into(),
                ]);
            }
            Action::ImportIssue {
                repository_id,
                number,
            } => {
                let repository = snapshot
                    .repositories
                    .iter()
                    .find(|repo| repo.id == repository_id)
                    .ok_or_else(|| Error::Text(text!("This repository is unavailable.")))?;
                let issue =
                    projects::providers::issues(&self.inner.http.client, repository, Some(number))
                        .await?
                        .into_iter()
                        .next()
                        .ok_or_else(|| Error::Text(text!("This issue is unavailable.")))?;
                if let Some(existing) = snapshot.tasks.iter().find(|task| {
                    task.issue
                        .as_ref()
                        .is_some_and(|linked| linked.url == issue.url)
                }) {
                    item_id = Some(existing.id.clone());
                } else {
                    let id =
                        Uuid::parse_str(request).map_err(|_| invalid("Invalid task identity."))?;
                    let mut task = projects::Task {
                        id: id.to_string(),
                        version: 1,
                        title: issue.title.clone(),
                        description: issue.body.clone(),
                        closed: issue.closed,
                        assigned_to: None,
                        assigned_name: None,
                        terminal_id: None,
                        repository_ids: vec![repository_id],
                        note: None,
                        issue: None,
                    };
                    Self::apply_linked_issue(&mut task, repository, issue);
                    written = Some(
                        self.project_write(
                            &credentials,
                            project,
                            id,
                            "task",
                            0,
                            &Payload::Task { task },
                        )
                        .await?,
                    );
                    item_id = Some(id.to_string());
                }
            }
        }
        if let Some(sequence) = written {
            self.sync_project(&credentials, project, Some(sequence))
                .await?;
        }
        let mut answer = json!({"type":"project.result","requestId":request,"operation":"project.act","projectId":project,"itemId":item_id,"action":args["action"]["type"]});
        // A slow history read can overlap another sync or a departure. Build the
        // live snapshot from the current cache only once that read has settled.
        let page = match before {
            Some(position) => self
                .older_messages(&credentials, project, position)
                .await
                .map(Some),
            None => Ok(None),
        };
        let mut events = Vec::new();
        if before.is_none() || refreshed {
            let current = self.show_project(&credentials, project).await?;
            let event = json!({"type":"project.snapshot", "content":current});
            if page.is_err() {
                self.emit_as(&credentials, event);
            } else {
                events.push(event.into());
            }
        }
        if let Some(page) = page? {
            answer["content"] = serde_json::to_value(page)?;
        }
        events.push(answer.into());
        Ok(events)
    }
}
