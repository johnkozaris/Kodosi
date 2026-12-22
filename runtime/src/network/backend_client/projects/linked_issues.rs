//! The tasks of a project that follow issues of GitHub and GitLab.

use super::*;

#[cfg(feature = "host")]
fn repo_origin(repository: &projects::Repository) -> Option<String> {
    reqwest::Url::parse(&repository.url)
        .ok()
        .map(|url| url.origin().ascii_serialization())
}

impl BackendClient {
    #[cfg(feature = "host")]
    pub(super) async fn spawn_linked_issues_sync(
        &self,
        credentials: &Credentials,
        project: Uuid,
        snapshot: &Snapshot,
    ) {
        let linked_tasks: Vec<(projects::Task, projects::Repository)> = snapshot
            .tasks
            .iter()
            .filter_map(|task| {
                let linked = task.issue.as_ref()?;
                let repository = snapshot
                    .repositories
                    .iter()
                    .find(|repo| repo.id == linked.repository_id)?
                    .clone();
                Some((task.clone(), repository))
            })
            .collect();
        if linked_tasks.is_empty() {
            return;
        }
        {
            let mut cache = self.inner.projects.lock().await;
            let Some(cached) = cache.projects.get_mut(&project) else {
                return;
            };
            if cached
                .issues_checked
                .is_some_and(|checked| checked.elapsed() < Duration::from_secs(30))
            {
                return;
            }
            cached.issues_checked = Some(tokio::time::Instant::now());
        }
        let this = self.clone();
        let credentials = credentials.clone();
        tokio::spawn(async move {
            let cancel = credentials.cancel.clone();
            let _ = cancel
                .run_until_cancelled(async move {
                    let updates = this.fetch_linked_issue_updates(linked_tasks).await;
                    if updates.is_empty() {
                        return;
                    }
                    let _operation = this.inner.operations.read().await;
                    if this.check_credentials(&credentials).is_err() {
                        return;
                    }
                    let Ok(Some(written)) = this
                        .write_linked_issue_updates(&credentials, project, updates)
                        .await
                    else {
                        return;
                    };
                    if this
                        .sync_project(&credentials, project, Some(written))
                        .await
                        .is_ok()
                        && let Ok(view) = this.show_project(&credentials, project).await
                    {
                        this.emit_as(
                            &credentials,
                            json!({"type":"project.snapshot","content":view}),
                        );
                    }
                })
                .await;
        });
    }

    #[cfg(not(feature = "host"))]
    pub(super) async fn spawn_linked_issues_sync(&self, _: &Credentials, _: Uuid, _: &Snapshot) {}

    #[cfg(feature = "host")]
    async fn fetch_linked_issue_updates(
        &self,
        linked_tasks: Vec<(projects::Task, projects::Repository)>,
    ) -> Vec<(projects::Task, projects::Repository, projects::Issue)> {
        use futures_util::stream::{self, StreamExt as _};

        let mut tokens: BTreeMap<(String, String), Option<Arc<Zeroizing<String>>>> =
            BTreeMap::new();
        for (_, repository) in &linked_tasks {
            let Some(origin) = repo_origin(repository) else {
                continue;
            };
            let key = (repository.provider.clone(), origin);
            if !tokens.contains_key(&key) {
                let auth = projects::providers::token_for(repository)
                    .await
                    .ok()
                    .flatten()
                    .map(Arc::new);
                tokens.insert(key, auth);
            }
        }
        let client = self.inner.http.client.clone();
        let fetched: Vec<_> = stream::iter(linked_tasks.into_iter().map(|(task, repository)| {
            let auth = repo_origin(&repository)
                .and_then(|origin| tokens.get(&(repository.provider.clone(), origin)))
                .cloned()
                .flatten();
            let client = client.clone();
            async move {
                let number = task.issue.as_ref().map(|linked| linked.number);
                let latest = match projects::providers::issues_with_token(
                    &client,
                    &repository,
                    number,
                    auth.as_deref().map(|value| value.as_str()),
                )
                .await
                {
                    Ok(mut issues) if !issues.is_empty() => Some(issues.remove(0)),
                    Ok(_) => None,
                    Err(error) => {
                        tracing::debug!(%error, "linked issue refresh will retry");
                        None
                    }
                };
                (task, repository, latest)
            }
        }))
        .buffer_unordered(4)
        .collect()
        .await;
        fetched
            .into_iter()
            .filter_map(|(task, repository, latest)| {
                let latest = latest?;
                (task.issue.as_ref() != Some(&latest)).then_some((task, repository, latest))
            })
            .collect()
    }

    #[cfg(feature = "host")]
    async fn write_linked_issue_updates(
        &self,
        credentials: &Credentials,
        project: Uuid,
        updates: Vec<(projects::Task, projects::Repository, projects::Issue)>,
    ) -> Result<Option<u64>> {
        let mut written = None;
        for (mut task, repository, latest) in updates {
            Self::apply_linked_issue(&mut task, &repository, latest);
            let id = Uuid::parse_str(&task.id).map_err(|_| invalid("Invalid task identity."))?;
            match self
                .project_write(
                    credentials,
                    project,
                    id,
                    "task",
                    task.version,
                    &Payload::Task { task: task.clone() },
                )
                .await
            {
                Ok(sequence) => {
                    written = written.max(Some(sequence));
                }
                Err(Error::Backend { status: 409, .. }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(written)
    }

    pub(super) fn apply_linked_issue(
        task: &mut projects::Task,
        repository: &projects::Repository,
        issue: projects::Issue,
    ) {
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

    pub(super) async fn update_linked_issue(
        &self,
        repositories: &[projects::Repository],
        task: &mut projects::Task,
        change: projects::TaskChange,
    ) -> Result<()> {
        if let Some(issue) = &task.issue {
            let repository = repositories
                .iter()
                .find(|repo| repo.id == issue.repository_id)
                .ok_or_else(|| Error::Text(text!("The task's repository is unavailable.")))?;
            let updated = projects::providers::update_issue(
                &self.inner.http.client,
                repository,
                issue.number,
                change,
            )
            .await?;
            Self::apply_linked_issue(task, repository, updated);
        }
        Ok(())
    }
}
