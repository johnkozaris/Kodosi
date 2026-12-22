//! The commands that start, read, type into, share and follow a session.

use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    arguments::{Action, AgentChoices, SessionAction, StartOptions, WaitState},
    devices, friends,
    link::{Cli, Context, path},
    print_json, projects, render, terminal, this_session,
};
use crate::{Error, Result};

pub(super) async fn run(action: SessionAction, cli: &mut Cli, data_root: &Path) -> Result<()> {
    let command = match action {
        SessionAction::List => return cli.show_status(render::sessions),
        SessionAction::Info { session } => {
            let entry = cli.context.session(cli.context.session_id(&session)?)?;
            return cli.show(entry, &render::session(entry, &cli.context));
        }
        SessionAction::Attach { session } => return attach(cli, data_root, &session).await,
        SessionAction::File { session, files } => return paste(cli, &session, &files).await,
        SessionAction::Share { session, friends } => {
            return share(cli, &session, &friends, true).await;
        }
        SessionAction::Unshare { session, friends } => {
            return share(cli, &session, &friends, false).await;
        }
        SessionAction::Start(options) => start(*options, cli).await?,
        SessionAction::Resume {
            provider,
            conversation,
            directory,
            name,
        } => {
            let name = name.unwrap_or_else(|| {
                crate::names::unused(provider.agent().label().to_owned(), &cli.context.names())
            });
            json!({"type":"session.create","name":name,"workingDir":path(&directory)?,"resume":{"provider":provider,"nativeConversationId":conversation}})
        }
        SessionAction::Show { session } => {
            json!({"type":"session.show","sessionId":cli.context.session_id(&session)?})
        }
        action => {
            let (session, kind, through_view, fields) = on_session(action)?;
            let id = cli.context.session_id(&session)?;
            let mut command = cli.context.for_session(kind, id)?;
            if let (Some(command), Value::Object(fields)) = (command.as_object_mut(), fields) {
                command.extend(fields);
            }
            if through_view {
                open_remote(cli, id).await?;
            }
            command
        }
    };
    cli.run(command).await
}

async fn start(options: StartOptions, cli: &mut Cli) -> Result<Value> {
    let StartOptions {
        name,
        directory,
        computer,
        project,
        branch,
        agent,
        choices,
        prompt,
    } = options;
    let agent = agent
        .map(|agent| agent_start(&agent, &choices))
        .transpose()?;
    let project = match project {
        Some(reference) => Some(projects::id(cli, &reference).await?),
        None => None,
    };
    let computer = match computer {
        Some(reference) => devices::computer(cli, &reference).await?,
        None => None,
    };
    if computer.is_some() && branch.is_some() && directory.is_none() {
        return Err(Error::Invalid(
            "Give --directory, the repository on that computer, for a new branch there.".into(),
        ));
    }
    let name = name.or_else(|| branch.clone()).unwrap_or_default();
    let directory = directory.or_else(|| branch.as_ref().map(|_| PathBuf::from(".")));
    let directory = match (directory, &computer) {
        (None, _) => None,
        (Some(directory), Some(computer)) => Some(remote_folder(cli, computer, directory).await?),
        (Some(directory), None) => Some(path(&directory)?),
    };
    Ok(
        json!({"type":"session.create","name":name,"workingDir":directory,"projectId":project,"branch":branch,"agent":agent,"prompt":prompt,"computer":computer}),
    )
}

fn agent_start(agent: &str, choices: &AgentChoices) -> Result<Value> {
    let AgentChoices {
        account,
        model,
        effort,
        context,
        permissions,
        output,
        fast,
        chat,
    } = choices;
    Ok(
        json!({"agent":super::agent_name(agent)?,"account":account,"model":model,"effort":effort,"context":context,"permissions":permissions,"output":output,"fast":fast,"chat":chat}),
    )
}

async fn remote_folder(cli: &mut Cli, computer: &str, directory: PathBuf) -> Result<String> {
    let directory = directory
        .into_string()
        .map_err(|_| Error::Invalid("The folder must be text.".into()))?;
    let bytes = directory.as_bytes();
    if directory.starts_with(['/', '\\'])
        || bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
    {
        return Ok(directory);
    }
    let listed = cli
        .request(json!({"type":"folders.list","computer":computer}))
        .await?;
    let home = listed["folders"]["home"]
        .as_str()
        .ok_or_else(|| Error::Other("The other computer did not name its home folder.".into()))?;
    let rest = match directory.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => rest,
        _ => directory.as_str(),
    }
    .trim_start_matches(['/', '\\']);
    let separator = if home.contains('\\') { '\\' } else { '/' };
    Ok(if rest.is_empty() {
        home.to_owned()
    } else {
        format!("{}{separator}{rest}", home.trim_end_matches(separator))
    })
}

/// The session, the command, whether it goes through an open view of the session, and its own fields.
fn on_session(action: SessionAction) -> Result<(String, &'static str, bool, Value)> {
    Ok(match action {
        SessionAction::Run {
            session,
            agent,
            choices,
        } => {
            let agent = agent_start(&agent, &choices)?;
            (session, "session.run", false, json!({"agent":agent}))
        }
        SessionAction::Read {
            session,
            history,
            conversation,
        } => (
            session,
            "session.read",
            true,
            json!({"history":history,"conversation":conversation}),
        ),
        SessionAction::Keys { session, keys } => {
            let text = keys.iter().map(|key| key_text(key));
            let text = text.collect::<Result<String>>()?;
            (session, "session.input", true, json!({"text":text}))
        }
        SessionAction::Message {
            session,
            text,
            agent,
        } => {
            let agent = agent.or_else(|| {
                std::env::var_os(crate::dosi::TOKEN_VARIABLE).map(|_| "Dosi".to_owned())
            });
            (
                session,
                "session.message",
                true,
                json!({"text":text,"fromSessionId":this_session(),"agent":agent}),
            )
        }
        SessionAction::Agent {
            session,
            model,
            effort,
            context,
            fast,
            permissions,
        } => (
            session,
            "session.agent",
            true,
            json!({"change":{"model":model,"effort":effort,"context":context,"fast":fast,"permissions":permissions}}),
        ),
        SessionAction::Input {
            session,
            text,
            enter,
        } => (
            session,
            "session.input",
            true,
            json!({"text":text,"enter":enter}),
        ),
        SessionAction::Rename { session, name } => {
            (session, "session.rename", false, json!({"name":name}))
        }
        SessionAction::Close { session } => (session, "session.close", true, json!({})),
        SessionAction::Interrupt { session } => (session, "session.interrupt", true, json!({})),
        SessionAction::Leave { session } => (session, "session.leave", false, json!({})),
        _ => return Err(Error::Invalid("unexpected command".into())),
    })
}

async fn share(cli: &mut Cli, session: &str, friends: &[String], add: bool) -> Result<()> {
    let id = cli.context.session_id(session)?;
    let known = friends::list(cli).await?;
    let chosen = friends
        .iter()
        .map(|friend| friends::id(&known, friend))
        .collect::<Result<BTreeSet<_>>>()?;
    let current = cli.context.session(id)?["sharedWith"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|user| user.as_str().map(str::to_owned))
        .collect::<BTreeSet<_>>();
    let users = if add {
        &current | &chosen
    } else if chosen.is_empty() {
        BTreeSet::new()
    } else {
        &current - &chosen
    };
    let started = tokio::time::Instant::now();
    let event = loop {
        let request_id = Uuid::now_v7().to_string();
        let mut command = cli.context.for_session("session.share", id)?;
        command["requestId"] = json!(request_id);
        command["userIds"] = json!(users);
        command["expectedUserIds"] = json!(current);
        match cli.request(command).await {
            Err(Error::Other(message))
                if message == crate::runtime::not_published().to_string()
                    && !cli.context.waited.contains(&request_id)
                    && started.elapsed() < Duration::from_secs(10) =>
            {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            result => break result?,
        }
    };
    let text = render::sharing(cli.context.session(id)?, &users, &known);
    cli.show(&event, &text)
}

async fn paste(cli: &mut Cli, session: &str, files: &[PathBuf]) -> Result<()> {
    let id = cli.context.session_id(session)?;
    let paths = files
        .iter()
        .map(std::path::absolute)
        .collect::<io::Result<Vec<_>>>()?;
    let mut command = cli.context.for_session("session.paste", id)?;
    command["files"] = json!(paths);
    open_remote(cli, id).await?;
    let answer = cli.request(command).await?;
    cli.show(&answer, "Kodosi pasted the paths of the files.")
}

/// A session of another computer takes commands only while this computer views it.
async fn open_remote(cli: &mut Cli, session: Uuid) -> Result<()> {
    if cli.context.session(session)?["kind"] != "remote" {
        return Ok(());
    }
    cli.request(json!({"type":"session.openRemote","sessionId":session}))
        .await
        .map(drop)
}

async fn attach(cli: &mut Cli, data_root: &Path, session: &str) -> Result<()> {
    let session = cli.context.session_id(session)?;
    open_remote(cli, session).await?;
    cli.request(
        json!({"type":"session.visible","sessionIds":[session],"watching":true,"onScreen":false}),
    )
    .await?;
    let attached = terminal::attach(data_root, session);
    tokio::pin!(attached);
    loop {
        tokio::select! {
            result = &mut attached => return result,
            event = cli.next() => { event?; }
        }
    }
}

fn targeted(action: &SessionAction) -> Option<&str> {
    match action {
        SessionAction::List | SessionAction::Start(_) | SessionAction::Resume { .. } => None,
        SessionAction::Info { session }
        | SessionAction::Show { session }
        | SessionAction::Read { session, .. }
        | SessionAction::Keys { session, .. }
        | SessionAction::Wait { session, .. }
        | SessionAction::Run { session, .. }
        | SessionAction::Attach { session }
        | SessionAction::Message { session, .. }
        | SessionAction::Agent { session, .. }
        | SessionAction::Input { session, .. }
        | SessionAction::File { session, .. }
        | SessionAction::Rename { session, .. }
        | SessionAction::Close { session }
        | SessionAction::Interrupt { session }
        | SessionAction::Share { session, .. }
        | SessionAction::Unshare { session, .. }
        | SessionAction::Leave { session } => Some(session),
    }
}

/// Asks for the list again when the command needs a session that the host did not name yet.
pub(super) async fn list(action: &Action, cli: &mut Cli) {
    if cli.context.user.is_none() {
        return;
    }
    let needs_refresh = match action {
        Action::Status | Action::Session(SessionAction::List) => true,
        Action::Session(session_action) => {
            targeted(session_action).is_some_and(|target| cli.context.session_id(target).is_err())
        }
        _ => false,
    };
    if needs_refresh {
        drop(
            tokio::time::timeout(
                Duration::from_secs(5),
                cli.request(json!({"type":"session.list"})),
            )
            .await,
        );
    }
}

impl WaitState {
    const fn name(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Prompt => "prompt",
            Self::Closed => "closed",
        }
    }

    fn reached(self, entry: Option<&Value>) -> bool {
        let Some(entry) = entry else {
            return matches!(self, Self::Closed);
        };
        let waiting = entry["waiting"].as_str();
        match self {
            Self::Working => entry["working"] == true,
            Self::Waiting => waiting == Some("blocked"),
            Self::Done => waiting == Some("done"),
            Self::Failed => waiting == Some("error"),
            Self::Prompt => entry["prompt"] == true,
            Self::Closed => false,
        }
    }
}

fn wait_outcome(until: &[WaitState], entry: Option<&Value>) -> Option<Result<WaitState>> {
    if let Some(state) = until.iter().find(|state| state.reached(entry)) {
        return Some(Ok(*state));
    }
    let closed = || Some("The session closed.".to_owned());
    let failure = entry.map_or_else(closed, render::offline)?;
    Some(Err(Error::Other(failure)))
}

pub(super) async fn wait(
    cli: &mut Cli,
    session: &str,
    until: &[WaitState],
    seconds: u64,
) -> Result<u8> {
    let id = cli.context.session_id(session)?.to_string();
    let listed_as = |context: &Context| {
        let entry = context.sessions.iter().find(|entry| entry["id"] == *id);
        entry.cloned()
    };
    let reached = tokio::time::timeout(Duration::from_secs(seconds), async {
        let mut listed = true;
        loop {
            let entry = listed_as(&cli.context);
            if (listed || entry.is_some())
                && let Some(outcome) = wait_outcome(until, entry.as_ref())
            {
                return outcome.map(|state| (state, entry.unwrap_or_default()));
            }
            listed = cli.next().await?["type"] == "sessions.snapshot";
        }
    })
    .await;
    if let Ok(reached) = reached {
        let (state, entry) = reached?;
        cli.show(&json!({"state":state.name(),"session":entry}), state.name())?;
        return Ok(0);
    }
    let entry = listed_as(&cli.context);
    let current = entry
        .as_ref()
        .map(render::state)
        .filter(|state| !state.is_empty());
    if cli.json {
        print_json(&json!({
            "timedOut": true,
            "afterSeconds": seconds,
            "currentState": current,
            "session": entry,
        }))?;
        return Ok(1);
    }
    Err(Error::Other(match current {
        Some(state) => format!("Timed out after {seconds}s; session is currently {state}."),
        None => format!("Timed out after {seconds}s."),
    }))
}

fn key_text(key: &str) -> Result<String> {
    let named = match key.to_ascii_lowercase().as_str() {
        "enter" | "return" => "\r",
        "tab" => "\t",
        "escape" | "esc" => "\u{1b}",
        "backspace" => "\u{7f}",
        "delete" => "\u{1b}[3~",
        "up" => "\u{1b}[A",
        "down" => "\u{1b}[B",
        "right" => "\u{1b}[C",
        "left" => "\u{1b}[D",
        "home" => "\u{1b}[H",
        "end" => "\u{1b}[F",
        "pageup" => "\u{1b}[5~",
        "pagedown" => "\u{1b}[6~",
        "space" => " ",
        control => {
            return control
                .strip_prefix("ctrl-")
                .and_then(|letter| {
                    let [letter] = letter.as_bytes() else {
                        return None;
                    };
                    letter
                        .is_ascii_lowercase()
                        .then(|| char::from(letter - b'a' + 1).to_string())
                })
                .ok_or_else(|| {
                    Error::Invalid(format!(
                        "Unknown key {key}. Use enter, tab, escape, backspace, delete, up, down, left, right, home, end, pageup, pagedown, space or ctrl- and a letter."
                    ))
                });
        }
    };
    Ok(named.to_owned())
}
