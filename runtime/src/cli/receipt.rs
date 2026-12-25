//! The step that Dosi's conversation shows for a line of the `kodosi` command.

use std::path::{Component, Path};

use clap::{CommandFactory as _, FromArgMatches as _};

use super::{
    arguments::{Action, Arguments, DosiAction, SessionAction},
    projects::{Arguments as InProject, ProjectAction, TaskAction},
};
use crate::{
    canvas::{BrowserCommand, MOST_KEY, is_address},
    deeds::{Deed, DeedTarget},
    dosi::{
        CanvasTarget,
        receipt::{Receipt, Shown, simple, target},
    },
    paths,
    pipe::{BROWSER_PIPE, SCREEN_PIPE},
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
        Action::Agent(_) => Some(simple(Deed::Look, DeedTarget::Agent, None, None)),
        Action::Show { things } => shown(folder, things.first()?.to_str()?),
        Action::Browser { arguments } => Some(browser(&arguments)),
        Action::Doc { arguments } => document(&arguments),
        Action::Dosi(DosiAction::Ask { .. }) => Some(Shown::Hidden),
        Action::Dosi(DosiAction::Search { words }) => {
            Some(simple(Deed::Search, DeedTarget::Query, Some(&words), None))
        }
        _ => None,
    }
}

fn session(action: SessionAction) -> Shown {
    use SessionAction as Session;
    let (action, session, text) = match action {
        Session::List => {
            return simple(Deed::Look, DeedTarget::Terminals, None, None);
        }
        Session::Start(options) => match options.agent {
            Some(agent) => {
                return simple(Deed::Start, DeedTarget::Agent, Some(&agent), options.prompt);
            }
            None => (Deed::Start, options.name.unwrap_or_default(), None),
        },
        Session::Resume { name, .. } => (Deed::Start, name.unwrap_or_default(), None),
        Session::Run { session, agent, .. } => (Deed::Start, session, Some(agent)),
        Session::Info { session } | Session::Read { session, .. } => (Deed::Read, session, None),
        Session::Show { session } | Session::Attach { session } => (Deed::Show, session, None),
        Session::Wait { session, .. } => (Deed::Wait, session, None),
        Session::Interrupt { session } => (Deed::Interrupt, session, None),
        Session::Close { session } => (Deed::Close, session, None),
        Session::Keys { session, keys } => (Deed::Press, session, Some(keys.join(" "))),
        Session::Input { session, text, .. } => (Deed::Type, session, Some(text)),
        Session::Rename { session, name } => (Deed::Edit, session, Some(name)),
        Session::Message { session, .. }
        | Session::Agent { session, .. }
        | Session::File { session, .. }
        | Session::Share { session, .. }
        | Session::Unshare { session, .. }
        | Session::Leave { session } => (Deed::Other, session, None),
    };
    simple(action, DeedTarget::Terminal, Some(&session), text)
}

fn project(arguments: InProject) -> Shown {
    let (action, text) = match arguments.action {
        ProjectAction::List => {
            return simple(Deed::Look, DeedTarget::Projects, None, None);
        }
        ProjectAction::Context
        | ProjectAction::Read { .. }
        | ProjectAction::Task(TaskAction::List { .. }) => (Deed::Read, None),
        ProjectAction::Wait { .. } => (Deed::Wait, None),
        ProjectAction::Show => (Deed::Show, None),
        ProjectAction::Post { text, .. } => (Deed::Post, Some(text)),
        ProjectAction::Task(
            TaskAction::Create { title: task, .. }
            | TaskAction::Claim { task }
            | TaskAction::Release { task }
            | TaskAction::Close { task, .. }
            | TaskAction::Reopen { task }
            | TaskAction::Import {
                repository: task, ..
            },
        ) => (Deed::Edit, Some(task)),
        _ => (Deed::Other, None),
    };
    simple(
        action,
        DeedTarget::Project,
        arguments.project.as_deref(),
        text,
    )
}

fn on_canvas(kind: DeedTarget, value: &str, key: &str) -> Shown {
    let mut target = target(kind, value);
    target.canvas = Some(CanvasTarget {
        key: key.to_owned(),
        device: None,
    });
    Shown::Receipt(Receipt {
        action: Deed::Show,
        target: Some(target),
        text: None,
    })
}

fn shown(folder: &Path, thing: &str) -> Option<Shown> {
    Some(match thing {
        "browser" => on_canvas(DeedTarget::Tool, thing, BROWSER_PIPE),
        "screen" | "window" => on_canvas(DeedTarget::Tool, thing, SCREEN_PIPE),
        address if is_address(address) => on_canvas(DeedTarget::Url, thing, BROWSER_PIPE),
        path => {
            // The canvas names a file by its real path on this computer.
            let path = folder.join(path);
            let key =
                kodosi_os::fs::canonicalize(&path).unwrap_or_else(|_| path.components().collect());
            if key.components().any(|part| part == Component::ParentDir) {
                return None;
            }
            on_canvas(
                DeedTarget::File,
                thing,
                key.to_str().filter(|key| key.len() <= MOST_KEY)?,
            )
        }
    })
}

fn browser(words: &[String]) -> Shown {
    let command = BrowserCommand::parse(words);
    if let Some(site) = command.opened() {
        return on_canvas(DeedTarget::Url, &site, BROWSER_PIPE);
    }
    let words = command.words();
    simple(
        Deed::Other,
        DeedTarget::Tool,
        Some("browser"),
        (!words.is_empty()).then_some(words),
    )
}

fn document(words: &[String]) -> Option<Shown> {
    let (verb, rest) = words.split_first()?;
    let action = match verb.as_str() {
        "new" | "apply" => Deed::Edit,
        "read" | "check" | "selection" | "render" => Deed::Read,
        _ => return None,
    };
    let file = rest.iter().find(|word| !word.starts_with("--"))?;
    Some(simple(
        action,
        DeedTarget::File,
        Some(paths::name(file)),
        None,
    ))
}
