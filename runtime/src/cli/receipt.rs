//! The step that Dosi's conversation shows for a line of the `kodosi` command.

use std::path::{Component, Path};

use clap::{CommandFactory as _, FromArgMatches as _};

use super::{
    arguments::{Action, Arguments, DosiAction as Dosi, SessionAction},
    projects::{Arguments as InProject, ProjectAction, TaskAction},
};
use crate::{
    canvas::{BROWSER_PIPE, BrowserCommand, MOST_KEY, SCREEN_PIPE, is_address},
    dosi::{
        CanvasTarget, DosiAction, DosiTargetKind,
        receipt::{Receipt, Shown, simple, target},
    },
};

/// The step that Dosi's conversation shows for a line of this CLI. An error in the line, such as
/// quotes that only the shell can read, leaves what stands before it.
pub(crate) fn of(folder: &Path, words: &[String]) -> Option<Shown> {
    let line = std::iter::once("kodosi").chain(words.iter().map(String::as_str));
    let read = Arguments::command()
        .ignore_errors(true)
        .try_get_matches_from(line)
        .ok()?;
    match Arguments::from_arg_matches(&read).ok()?.command {
        Action::Session(action) => Some(session(action)),
        Action::Project(arguments) => Some(project(arguments)),
        Action::Agent(_) => Some(simple(DosiAction::Look, DosiTargetKind::Agent, None, None)),
        Action::Show { things } => shown(folder, things.first()?.to_str()?),
        Action::Browser { arguments } => Some(browser(&arguments)),
        Action::Doc { arguments } => document(&arguments),
        Action::Dosi(Dosi::Ask { .. }) => Some(Shown::Hidden),
        Action::Dosi(Dosi::Search { words }) => Some(simple(
            DosiAction::Search,
            DosiTargetKind::Query,
            Some(&words),
            None,
        )),
        _ => None,
    }
}

fn session(action: SessionAction) -> Shown {
    use SessionAction as Session;
    let (action, session, text) = match action {
        Session::List => {
            return simple(DosiAction::Look, DosiTargetKind::Terminals, None, None);
        }
        Session::Start(options) => match options.agent {
            Some(agent) => {
                return simple(
                    DosiAction::Start,
                    DosiTargetKind::Agent,
                    Some(&agent),
                    options.prompt,
                );
            }
            None => (DosiAction::Start, options.name.unwrap_or_default(), None),
        },
        Session::Resume { name, .. } => (DosiAction::Start, name.unwrap_or_default(), None),
        Session::Run { session, agent, .. } => (DosiAction::Start, session, Some(agent)),
        Session::Info { session } | Session::Read { session, .. } => {
            (DosiAction::Read, session, None)
        }
        Session::Show { session } | Session::Attach { session } => {
            (DosiAction::Show, session, None)
        }
        Session::Wait { session, .. } => (DosiAction::Wait, session, None),
        Session::Interrupt { session } => (DosiAction::Interrupt, session, None),
        Session::Close { session } => (DosiAction::Close, session, None),
        Session::Keys { session, keys } => (DosiAction::Press, session, Some(keys.join(" "))),
        Session::Input { session, text, .. } => (DosiAction::Type, session, Some(text)),
        Session::Rename { session, name } => (DosiAction::Edit, session, Some(name)),
        Session::Message { session, .. }
        | Session::Agent { session, .. }
        | Session::File { session, .. }
        | Session::Share { session, .. }
        | Session::Unshare { session, .. }
        | Session::Leave { session } => (DosiAction::Other, session, None),
    };
    simple(action, DosiTargetKind::Terminal, Some(&session), text)
}

fn project(arguments: InProject) -> Shown {
    let (action, text) = match arguments.action {
        ProjectAction::List => {
            return simple(DosiAction::Look, DosiTargetKind::Projects, None, None);
        }
        ProjectAction::Context
        | ProjectAction::Read { .. }
        | ProjectAction::Task(TaskAction::List { .. }) => (DosiAction::Read, None),
        ProjectAction::Wait { .. } => (DosiAction::Wait, None),
        ProjectAction::Show => (DosiAction::Show, None),
        ProjectAction::Post { text, .. } => (DosiAction::Post, Some(text)),
        ProjectAction::Task(
            TaskAction::Create { title: task, .. }
            | TaskAction::Claim { task }
            | TaskAction::Release { task }
            | TaskAction::Close { task, .. }
            | TaskAction::Reopen { task }
            | TaskAction::Import {
                repository: task, ..
            },
        ) => (DosiAction::Edit, Some(task)),
        _ => (DosiAction::Other, None),
    };
    simple(
        action,
        DosiTargetKind::Project,
        arguments.project.as_deref(),
        text,
    )
}

fn on_canvas(kind: DosiTargetKind, value: &str, key: &str) -> Shown {
    let mut target = target(kind, value);
    target.canvas = Some(CanvasTarget {
        key: key.to_owned(),
        device: None,
    });
    Shown::Receipt(Receipt {
        action: DosiAction::Show,
        target: Some(target),
        text: None,
    })
}

fn shown(folder: &Path, thing: &str) -> Option<Shown> {
    Some(match thing {
        "browser" => on_canvas(DosiTargetKind::Tool, thing, BROWSER_PIPE),
        "screen" | "window" => on_canvas(DosiTargetKind::Tool, thing, SCREEN_PIPE),
        address if is_address(address) => on_canvas(DosiTargetKind::Url, thing, BROWSER_PIPE),
        path => {
            // The canvas names a file by its real path on this computer.
            let path = folder.join(path);
            let key =
                kodosi_os::fs::canonicalize(&path).unwrap_or_else(|_| path.components().collect());
            if key.components().any(|part| part == Component::ParentDir) {
                return None;
            }
            on_canvas(
                DosiTargetKind::File,
                thing,
                key.to_str().filter(|key| key.len() <= MOST_KEY)?,
            )
        }
    })
}

fn browser(words: &[String]) -> Shown {
    let command = BrowserCommand::parse(words);
    if let Some(site) = command.opened() {
        return on_canvas(DosiTargetKind::Url, &site, BROWSER_PIPE);
    }
    let words = command.words();
    simple(
        DosiAction::Other,
        DosiTargetKind::Tool,
        Some("browser"),
        (!words.is_empty()).then_some(words),
    )
}

fn document(words: &[String]) -> Option<Shown> {
    let (verb, rest) = words.split_first()?;
    let action = match verb.as_str() {
        "new" | "apply" => DosiAction::Edit,
        "read" | "check" | "selection" | "render" => DosiAction::Read,
        _ => return None,
    };
    let file = rest.iter().find(|word| !word.starts_with("--"))?;
    let name = file.rsplit(['/', '\\']).next();
    Some(simple(action, DosiTargetKind::File, name, None))
}
