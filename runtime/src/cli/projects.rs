//! The commands for projects: members, chat, tasks, repositories and sessions.

use std::{path::PathBuf, time::Duration};

use clap::Subcommand;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    arguments::SESSION,
    friends,
    link::{Cli, Context, only, referred},
    print_json, render, this_session,
};
use crate::{
    Error, Result,
    projects::{Action, Issue, Snapshot, TaskChange},
    protocol::{GitHubState, RepositoryList, refers_to, short_id},
};

#[derive(clap::Args)]
pub(super) struct Arguments {
    #[arg(
        long = "project",
        value_name = "PROJECT",
        global = true,
        help = "The project: its name, its ID or the end of its ID that `kodosi project list` shows. The default is the project of this session"
    )]
    pub(super) project: Option<String>,
    #[command(subcommand)]
    pub(super) action: ProjectAction,
}
#[derive(Subcommand)]
pub(super) enum ProjectAction {
    /// List your projects and pending project invitations.
    List,
    /// Create a new project.
    Create { name: String },
    /// Rename the project.
    Rename { name: String },
    /// Delete the project (its sessions keep running).
    Delete,
    /// Invite a friend to the project.
    Invite { friend: String },
    /// Accept a project invitation.
    Accept {
        #[arg(help = INVITATION)]
        name: String,
    },
    /// Reject a project invitation.
    Reject {
        #[arg(help = INVITATION)]
        name: String,
    },
    /// Remove a member from the project.
    RemoveMember {
        /// Friend username or user ID from `kodosi project context`.
        member: String,
    },
    /// Leave the project.
    Leave,
    /// Show the project's details, members, sessions, tasks, and repositories.
    Context,
    /// Open the project in the Kodosi app.
    Show,
    /// Read the project's chat.
    Read {
        /// Only show messages after this position.
        #[arg(long)]
        since: Option<u64>,
        /// Only show messages before this position.
        #[arg(long)]
        before: Option<u64>,
    },
    /// Post a message to the project's chat.
    Post {
        text: String,
        /// Name of the posting agent (e.g., Claude Code).
        #[arg(long)]
        agent: Option<String>,
    },
    /// Delete a message you or your agent posted (members see a deleted placeholder).
    DeleteMessage {
        /// Message ID or short ID from `kodosi project read`.
        message: String,
    },
    /// Clear the project's chat up to now for yourself on all devices (other members keep it).
    Clear,
    /// Wait for new activity in the project.
    Wait {
        /// Maximum wait time in seconds.
        #[arg(long, default_value_t = 60)]
        timeout: u64,
        /// Wait for activity after this sequence number.
        #[arg(long)]
        after: Option<u64>,
    },
    /// Share full control of a session with all project members (defaults to this session).
    Share {
        #[arg(help = SESSION)]
        session: Option<String>,
    },
    /// Remove a session from its project (defaults to this session).
    Unshare {
        #[arg(help = SESSION)]
        session: Option<String>,
    },
    /// Manage project tasks.
    #[command(subcommand)]
    Task(TaskAction),
    /// Manage project repositories.
    #[command(subcommand)]
    Repo(RepoAction),
}
#[derive(Subcommand)]
pub(super) enum TaskAction {
    /// List project tasks.
    List {
        /// Only list open, unclaimed tasks.
        #[arg(long)]
        available: bool,
    },
    /// Create a new unclaimed task.
    Create {
        title: String,
        /// Task description.
        #[arg(long, default_value = "")]
        description: String,
        /// Link a project repository (by name or URL from `kodosi project repo list`); repeatable.
        #[arg(long = "repo")]
        repositories: Vec<String>,
        /// Also open this task as an issue in the specified project repository (kept in sync).
        #[arg(long)]
        issue: Option<String>,
    },
    /// Claim a task.
    Claim {
        #[arg(help = TASK)]
        task: String,
    },
    /// Release a claimed task back to the pool.
    Release {
        #[arg(help = TASK)]
        task: String,
    },
    /// Close a task.
    Close {
        #[arg(help = TASK)]
        task: String,
        /// Result summary or pull request URL.
        #[arg(long)]
        note: Option<String>,
    },
    /// Reopen a closed task.
    Reopen {
        #[arg(help = TASK)]
        task: String,
    },
    /// Import a GitHub or Gitea issue as a synced project task.
    Import {
        #[arg(help = REPOSITORY)]
        repository: String,
        number: u64,
    },
}
#[derive(Subcommand)]
pub(super) enum RepoAction {
    /// List linked repositories.
    List {
        /// List repositories available to add (local session origins and your GitHub repos).
        #[arg(long)]
        available: bool,
    },
    /// Link a repository (defaults to the current directory's git origin).
    Add {
        /// Repository URL, or a name from `kodosi project repo list --available`.
        repository: Option<String>,
        /// Use the git origin of the checkout in this directory.
        #[arg(long)]
        directory: Option<PathBuf>,
        /// Hosting provider (github or gitea) when it cannot be inferred from the URL.
        #[arg(long)]
        provider: Option<String>,
    },
    /// List open issues in a linked repository.
    Issues {
        #[arg(help = REPOSITORY)]
        repository: String,
    },
}

const INVITATION: &str =
    "The project of the invitation, by the name that `kodosi project list` shows";
const TASK: &str =
    "The task: its title, its ID or the end of its ID that `kodosi project task list` shows";
const REPOSITORY: &str =
    "The repository: its name or address that `kodosi project repo list` shows";

fn this_agent(context: &Context) -> Option<String> {
    if std::env::var_os(crate::dosi::TOKEN_VARIABLE).is_some() {
        return Some("Dosi".to_owned());
    }
    let id = Uuid::parse_str(&this_session()?).ok()?;
    let program = context.session(id).ok()?["program"].as_str()?;
    crate::agents::Agent::named(program).map(|agent| agent.label().to_owned())
}

pub(super) async fn run(args: Arguments, cli: &mut Cli) -> Result<()> {
    let command = match &args.action {
        ProjectAction::List => {
            let catalog = list(cli).await?;
            return cli.show(&catalog, &render::projects(&catalog));
        }
        ProjectAction::Unshare { session: chosen } => {
            return share_session(cli, None, chosen.clone()).await;
        }
        ProjectAction::Create { name } => Some(json!({"type":"project.create","name":name})),
        ProjectAction::Accept { name } => {
            let catalog = list(cli).await?;
            Some(answer("project.invitation.accept", &catalog, name)?)
        }
        ProjectAction::Reject { name } => {
            let catalog = list(cli).await?;
            Some(answer("project.invitation.reject", &catalog, name)?)
        }
        _ => None,
    };
    if let Some(command) = command {
        return cli.run(command).await;
    }
    let project = resolved(cli, args.project.as_deref()).await?;
    let command = match &args.action {
        ProjectAction::Context => return show_context(cli, &project).await,
        ProjectAction::Share { session: chosen } => {
            return share_session(cli, Some(&project), chosen.clone()).await;
        }
        ProjectAction::Rename { name } => Some(json!({"type":"project.rename","name":name})),
        ProjectAction::Show => Some(json!({"type":"project.show"})),
        ProjectAction::Delete => Some(json!({"type":"project.delete"})),
        ProjectAction::Leave => Some(json!({"type":"project.leave"})),
        ProjectAction::Invite { friend } => {
            let user = friends::id(&friends::list(cli).await?, friend)?;
            Some(json!({"type":"project.invite","userId":user}))
        }
        ProjectAction::RemoveMember { member } => {
            let user = if Uuid::parse_str(member).is_ok() {
                member.clone()
            } else {
                friends::id(&friends::list(cli).await?, member)?
            };
            Some(json!({"type":"project.removeMember","userId":user}))
        }
        _ => None,
    };
    if let Some(mut command) = command {
        command["projectId"] = json!(project);
        return cli.run(command).await;
    }
    match args.action {
        ProjectAction::Post { text, agent } => {
            let action = Action::Post {
                text,
                agent: agent.or_else(|| this_agent(&cli.context)),
                terminal_id: this_session(),
            };
            return act(cli, &project, action).await;
        }
        ProjectAction::Clear => {
            return act(cli, &project, Action::ClearConversation).await;
        }
        _ => {}
    }
    let before = match &args.action {
        ProjectAction::Read { before, .. } => *before,
        _ => None,
    };
    let initial = call(cli, &project, Action::Read { before }).await?;
    let mut snapshot: Snapshot = serde_json::from_value(initial["content"].clone())?;
    match args.action {
        ProjectAction::Read { since, before } => {
            if let Some(after) = since {
                snapshot.messages.retain(|message| message.position > after);
            }
            let text = read_text(&snapshot, since, before);
            cli.show(&json!(snapshot), &text)
        }
        ProjectAction::Wait { timeout, after } => {
            wait(cli, &project, &snapshot, after, timeout).await
        }
        ProjectAction::DeleteMessage { message } => {
            let action = Action::DeleteMessage {
                message_id: message_id(&snapshot, &message)?,
            };
            act(cli, &project, action).await
        }
        ProjectAction::Task(TaskAction::List { available }) => {
            show_tasks(cli, &snapshot, available)
        }
        ProjectAction::Task(action) => act(cli, &project, task_action(action, &snapshot)?).await,
        ProjectAction::Repo(action) => repository(cli, action, &project, &snapshot).await,
        _ => Err(Error::Invalid("Unsupported project action.".into())),
    }
}

async fn repository(
    cli: &mut Cli,
    action: RepoAction,
    project: &str,
    snapshot: &Snapshot,
) -> Result<()> {
    let action = match action {
        RepoAction::List { available: false } => {
            return cli.show(
                &json!({"repositories":snapshot.repositories}),
                &snapshot
                    .repositories
                    .iter()
                    .map(|repo| format!("{}  {}", repo.name, repo.url))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        RepoAction::List { available: true } => {
            let choices = repository_choices(cli, project).await?;
            return show_choices(cli, &addable(choices, snapshot));
        }
        RepoAction::Add {
            repository: Some(name),
            ..
        } if !name.contains(':') => chosen(&repository_choices(cli, project).await?, &name)?,
        RepoAction::Issues { repository } => Action::Issues {
            repository_id: repo_id(snapshot, &repository)?,
        },
        RepoAction::Add {
            repository,
            directory,
            provider,
        } => {
            let url = match repository {
                Some(url) => url,
                None => {
                    crate::git::origin(directory.as_deref().unwrap_or(std::path::Path::new(".")))
                        .await
                        .ok_or_else(|| {
                            Error::Invalid(
                        "Choose a repository URL or a working folder with an origin remote.".into(),
                    )
                        })?
                }
            };
            Action::AddRepository { url, provider }
        }
    };
    act(cli, project, action).await
}

async fn act(cli: &mut Cli, project: &str, action: Action) -> Result<()> {
    let result = call(cli, project, action).await?;
    if !result["issues"].is_null() {
        let issues: Vec<Issue> = serde_json::from_value(result["issues"].clone())?;
        return cli.show(&result["issues"], &issue_lines(&issues));
    }
    let suffix = result["result"]["itemId"]
        .as_str()
        .map_or_else(String::new, |id| format!(" {}", short_id(id)));
    cli.show(&result, &format!("Done.{suffix}"))
}

async fn list(cli: &mut Cli) -> Result<Value> {
    cli.request(json!({"type":"project.list"})).await?;
    let listed = cli.context.latest.get("projects.snapshot").cloned();
    listed.ok_or_else(|| Error::Other("Kodosi did not list the projects.".into()))
}

pub(super) async fn id(cli: &mut Cli, reference: &str) -> Result<String> {
    resolved(cli, Some(reference)).await
}

/// The project that a person names, or else the one of this session, from the list that the host
/// has or from a new one.
async fn resolved(cli: &mut Cli, reference: Option<&str>) -> Result<String> {
    let listed = cli.context.latest.get("projects.snapshot");
    if let Some(Ok(id)) = listed.map(|catalog| resolve(reference, catalog, &cli.context)) {
        return Ok(id);
    }
    let catalog = list(cli).await?;
    resolve(reference, &catalog, &cli.context)
}

fn resolve(reference: Option<&str>, catalog: &Value, context: &Context) -> Result<String> {
    if let Some(reference) = reference {
        let projects = catalog["projects"].as_array().into_iter().flatten();
        let matches = referred(projects, ("id", "name"), reference);
        return only(&matches, "project", reference, "kodosi project list").map(str::to_owned);
    }
    if let Some(id) = this_session().and_then(|id| {
        context
            .sessions
            .iter()
            .find(|session| session["id"].as_str() == Some(&id))
            .and_then(|session| session["projectId"].as_str())
            .map(str::to_owned)
    }) {
        return Ok(id);
    }
    let list = catalog["projects"]
        .as_array()
        .ok_or_else(|| Error::Invalid("Create or join a project first.".into()))?;
    if list.len() != 1 {
        return Err(Error::Invalid(
            "Choose a project with --project, or run this command inside one of its sessions."
                .into(),
        ));
    }
    list[0]["id"]
        .as_str()
        .map(str::to_owned)
        .ok_or(Error::Stale)
}

async fn show_context(cli: &mut Cli, project: &str) -> Result<()> {
    let event = cli
        .request(json!({"type":"project.open","projectId":project}))
        .await?;
    let read = call(cli, project, Action::Read { before: None }).await?;
    let snapshot: Snapshot = serde_json::from_value(read["content"].clone())?;
    let sessions = cli
        .context
        .sessions
        .iter()
        .filter(|session| session["projectId"].as_str() == Some(project))
        .collect::<Vec<_>>();
    print_json(&json!({
        "project":event["project"],"members":event["members"],"sessions":sessions,
        "currentSessionId":this_session(),"tasks":snapshot.tasks,
        "repositories":snapshot.repositories,"sequence":snapshot.sequence
    }))
}

async fn share_session(cli: &mut Cli, project: Option<&str>, chosen: Option<String>) -> Result<()> {
    let reference = chosen
        .or_else(this_session)
        .ok_or_else(|| Error::Invalid("Choose a session.".into()))?;
    let id = cli.context.session_id(&reference)?;
    let session = cli.context.session(id)?;
    let mut command = cli.context.for_session("session.attachProject", id)?;
    command["projectId"] = json!(project);
    command["expectedProjectId"] = json!(session["projectId"]);
    command["expectedUserIds"] = json!(session["sharedWith"]);
    let event = cli.request(command).await?;
    let text = if project.is_some() {
        "The session is shared with the project."
    } else {
        "The session is no longer shared with a project."
    };
    cli.show(&event, text)
}

fn answer(operation: &str, catalog: &Value, reference: &str) -> Result<Value> {
    let matches = catalog["invitations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|invitation| {
            let text = |key: &str| invitation[key].as_str().unwrap_or_default();
            invitation["id"] == reference
                || refers_to(reference, text("projectId"), text("projectName"))
        })
        .filter_map(|invitation| invitation["id"].as_str())
        .collect::<Vec<_>>();
    let id = only(&matches, "invitation", reference, "kodosi project list")?;
    Ok(json!({"type":operation,"invitationId":id}))
}

async fn wait(
    cli: &mut Cli,
    project: &str,
    snapshot: &Snapshot,
    after: Option<u64>,
    timeout: u64,
) -> Result<()> {
    if timeout == 0 || timeout > 3600 {
        return Err(Error::Invalid(
            "Use a wait timeout from 1 to 3600 seconds.".into(),
        ));
    }
    let after = after.unwrap_or(snapshot.sequence);
    if snapshot.sequence > after {
        return print_json(&json!(snapshot));
    }
    let next = tokio::time::timeout(Duration::from_secs(timeout), async {
        loop {
            let content = cli.until("project.snapshot").await?["content"].take();
            let sequence = content["sequence"].as_u64();
            if content["projectId"] == project && sequence.is_some_and(|sequence| sequence > after)
            {
                return Ok::<_, Error>(content);
            }
        }
    })
    .await;
    match next {
        Ok(value) => print_json(&value?),
        Err(_) => print_json(&json!({
            "projectId": project,
            "sequence": after,
            "timedOut": true,
            "afterSeconds": timeout,
        })),
    }
}

fn issue_lines(issues: &[Issue]) -> String {
    issues
        .iter()
        .map(|issue| {
            let state = if issue.closed { "closed" } else { "open" };
            format!("#{}  {state}  {}", issue.number, issue.title)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn show_tasks(cli: &Cli, snapshot: &Snapshot, available: bool) -> Result<()> {
    let tasks = snapshot
        .tasks
        .iter()
        .filter(|task| !available || (!task.closed && task.assigned_to.is_none()))
        .collect::<Vec<_>>();
    let text = tasks
        .iter()
        .map(|task| {
            format!(
                "{}  {}  {}",
                short_id(&task.id),
                if task.closed {
                    "done"
                } else if task.assigned_to.is_some() {
                    "in progress"
                } else {
                    "up for grabs"
                },
                task.title
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    cli.show(&json!({"tasks":tasks}), &text)
}

fn task_action(action: TaskAction, snapshot: &Snapshot) -> Result<Action> {
    let (reference, change, note) = match action {
        TaskAction::Create {
            title,
            description,
            repositories,
            issue,
        } => {
            return Ok(Action::CreateTask {
                title,
                description,
                repository_ids: repositories
                    .iter()
                    .map(|reference| repo_id(snapshot, reference))
                    .collect::<Result<_>>()?,
                terminal_id: this_session(),
                issue_repository_id: issue
                    .map(|reference| repo_id(snapshot, &reference))
                    .transpose()?,
            });
        }
        TaskAction::Import { repository, number } => {
            return Ok(Action::ImportIssue {
                repository_id: repo_id(snapshot, &repository)?,
                number,
            });
        }
        TaskAction::Claim { task } => (task, TaskChange::Claim, None),
        TaskAction::Release { task } => (task, TaskChange::Release, None),
        TaskAction::Close { task, note } => (task, TaskChange::Close, note),
        TaskAction::Reopen { task } => (task, TaskChange::Reopen, None),
        TaskAction::List { .. } => return Err(Error::Invalid("Expected a task change.".into())),
    };
    let tasks = snapshot
        .tasks
        .iter()
        .map(|task| (task.id.as_str(), task.title.as_str()));
    let matching = crate::protocol::referred(&reference, tasks);
    Ok(Action::UpdateTask {
        task_id: only(&matching, "task", &reference, "kodosi project task list")?.to_owned(),
        change,
        note,
        terminal_id: this_session(),
    })
}

async fn repository_choices(cli: &mut Cli, project: &str) -> Result<RepositoryList> {
    let mut answer = cli
        .request(json!({"type":"repositories.list","projectId":project}))
        .await?;
    Ok(serde_json::from_value(answer["repositories"].take())?)
}

fn addable(mut list: RepositoryList, snapshot: &Snapshot) -> RepositoryList {
    list.repositories.retain(|choice| {
        !snapshot
            .repositories
            .iter()
            .any(|linked| linked.url.eq_ignore_ascii_case(&choice.url))
    });
    list
}

fn show_choices(cli: &Cli, list: &RepositoryList) -> Result<()> {
    let mut lines = list
        .repositories
        .iter()
        .map(|choice| {
            let private = if choice.private { "  private" } else { "" };
            format!("{}  {}{private}", choice.name, choice.url)
        })
        .collect::<Vec<_>>();
    if lines.is_empty() {
        lines.push("No repositories to add.".to_owned());
    }
    match list.github {
        GitHubState::Ready => {}
        GitHubState::SignedOut => {
            lines.push("Run `gh auth login` to list your GitHub repositories too.".to_owned());
        }
        GitHubState::Missing => {
            lines.push("Install GitHub CLI to list your GitHub repositories too.".to_owned());
        }
    }
    cli.show(&json!(list), &lines.join("\n"))
}

fn chosen(list: &RepositoryList, name: &str) -> Result<Action> {
    let matching = list
        .repositories
        .iter()
        .filter(|choice| choice.name.eq_ignore_ascii_case(name))
        .map(|choice| choice.url.as_str())
        .collect::<Vec<_>>();
    let url = only(
        &matching,
        "repository",
        name,
        "kodosi project repo list --available",
    )?;
    Ok(Action::AddRepository {
        url: url.to_owned(),
        provider: None,
    })
}

fn repo_id(snapshot: &Snapshot, reference: &str) -> Result<String> {
    let matching = snapshot
        .repositories
        .iter()
        .filter(|repo| refers_to(reference, &repo.id, &repo.name) || repo.url == reference)
        .map(|repo| repo.id.as_str())
        .collect::<Vec<_>>();
    only(
        &matching,
        "repository",
        reference,
        "kodosi project repo list",
    )
    .map(str::to_owned)
}
fn message_id(snapshot: &Snapshot, reference: &str) -> Result<String> {
    if Uuid::parse_str(reference).is_ok() {
        return Ok(reference.to_owned());
    }
    let messages = snapshot
        .messages
        .iter()
        .map(|message| (message.id.as_str(), ""));
    let matching = crate::protocol::referred(reference, messages);
    only(&matching, "message", reference, "kodosi project read").map(str::to_owned)
}

fn read_text(snapshot: &Snapshot, since: Option<u64>, before: Option<u64>) -> String {
    match (snapshot.messages.is_empty(), since, before) {
        (false, ..) => chat(snapshot),
        (true, Some(_), _) => "No newer messages.".to_owned(),
        (true, None, Some(_)) => "No older messages.".to_owned(),
        (true, None, None) => "No messages. Post one: kodosi project post <text>".to_owned(),
    }
}

fn chat(snapshot: &Snapshot) -> String {
    snapshot
        .messages
        .iter()
        .map(|message| {
            let id = short_id(&message.id);
            if message.deleted {
                return format!("{id}  Message deleted");
            }
            format!(
                "{id}  {}{}: {}",
                message.author_name,
                message
                    .agent
                    .as_ref()
                    .map_or_else(String::new, |agent| format!(" · {agent}")),
                message.text
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

async fn call(cli: &mut Cli, project: &str, action: Action) -> Result<Value> {
    let result = cli
        .request(json!({"type":"project.act","projectId":project,"action":action}))
        .await?;
    let known = &cli.context.contents;
    let snapshot = match result.get("content") {
        Some(page) => page.clone(),
        None => known.get(project).cloned().unwrap_or_default(),
    };
    Ok(
        json!({"content":snapshot,"issues":result.get("issues").cloned().unwrap_or_default(),"result":result}),
    )
}
