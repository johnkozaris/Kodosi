use std::path::{Path, PathBuf};

use clap::Subcommand;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    arguments::Action,
    link::{Cli, Context, path},
    print_text,
};
use crate::{Error, Result};

const NO_SESSION: &str =
    "This shell is not in a running Kodosi session on this computer, so it has no canvas.";

#[derive(Subcommand)]
pub(super) enum CanvasAction {
    /// List items shown on this session's canvas.
    List,
    /// Remove items from this session's canvas by name, or pass --all.
    Remove {
        /// File name or path of each item to remove, or "browser" or "screen".
        names: Vec<String>,
        /// Remove all files from the canvas.
        #[arg(long, conflicts_with = "names")]
        all: bool,
    },
}

pub(super) fn canvas_here(context: &Context) -> Result<(Uuid, &Value)> {
    let session = super::this_session()
        .and_then(|id| Uuid::parse_str(&id).ok())
        .and_then(|id| Some((id, &context.session(id).ok()?["canvas"])));
    session
        .or_else(|| dosi_canvas(context))
        .ok_or_else(|| Error::Invalid(NO_SESSION.to_owned()))
}

fn dosi_canvas(context: &Context) -> Option<(Uuid, &Value)> {
    std::env::var_os(crate::dosi::TOKEN_VARIABLE)?;
    let canvases = context.latest.get("dosi.canvases")?["canvases"].as_array()?;
    let here = canvases.iter().find(|canvas| canvas["kind"] == "local")?;
    let id = Uuid::parse_str(here["id"].as_str()?).ok()?;
    Some((id, &here["canvas"]))
}

pub(super) async fn without_session(action: &Action, data_root: &Path) -> Result<Option<u8>> {
    match action {
        Action::Doc { arguments } => {
            if let Err(usage) = crate::documents::parse(arguments.clone()) {
                usage.print()?;
                return Ok(Some(u8::try_from(usage.exit_code()).unwrap_or(2)));
            }
        }
        Action::Browser { arguments } => {
            if let Some((text, code)) = crate::canvas::BrowserCommand::parse(arguments)
                .answer_alone(data_root)
                .await
                .map_err(|problem| Error::Other(problem.to_string()))?
            {
                print_text(&text)?;
                return Ok(Some(u8::try_from(code).unwrap_or(1)));
            }
        }
        Action::Show { .. } | Action::Canvas { .. } => {}
        _ => return Ok(None),
    }
    if super::this_session().is_none() && std::env::var_os(crate::dosi::TOKEN_VARIABLE).is_none() {
        return Err(Error::Invalid(NO_SESSION.to_owned()));
    }
    Ok(None)
}

const WINDOW: &str = "window";

pub(super) async fn show(things: &[PathBuf], cli: &mut Cli) -> Result<u8> {
    use_here(named(things)?, cli).await
}

pub(super) async fn browse(arguments: &[String], cli: &mut Cli) -> Result<u8> {
    use_here(json!({"type":"canvas.browser","arguments":arguments}), cli).await
}

pub(super) async fn document(arguments: &[String], cli: &mut Cli) -> Result<u8> {
    use_here(json!({"type":"canvas.document","arguments":arguments}), cli).await
}

/// Runs a command on the canvas of this session, from this folder, and gives its exit code.
async fn use_here(mut command: Value, cli: &mut Cli) -> Result<u8> {
    let (session, _) = canvas_here(&cli.context)?;
    command["sessionId"] = json!(session);
    command["folder"] = json!(path(Path::new("."))?);
    let event = cli.request(command).await?;
    let answer = &event["answer"];
    cli.show(&event, answer["text"].as_str().unwrap_or_default())?;
    let code = answer["code"].as_i64();
    Ok(code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}

fn named(things: &[PathBuf]) -> Result<Value> {
    let mut paths = Vec::new();
    let mut address = None;
    let mut browser = false;
    let mut screen = None;
    let mut things = things.iter();
    while let Some(thing) = things.next() {
        if thing.as_os_str() == crate::canvas::BROWSER_PIPE {
            browser = true;
            continue;
        }
        if thing.as_os_str() == crate::canvas::SCREEN_PIPE {
            screen = Some(json!({"kind":"screen"}));
            continue;
        }
        if thing.as_os_str() == WINDOW {
            let words = things
                .by_ref()
                .map(|word| word.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(" ");
            if words.is_empty() {
                return Err(Error::Invalid(
                    "Name the window by words of its app or title.".to_owned(),
                ));
            }
            screen = Some(json!({"kind":"window","words":words}));
            continue;
        }
        match thing
            .to_str()
            .filter(|word| crate::canvas::is_address(word))
        {
            Some(_) if address.is_some() => {
                return Err(Error::Invalid("Show one address at a time.".to_owned()));
            }
            Some(word) => address = Some(word.to_owned()),
            None => paths.push(path(thing)?),
        }
    }
    Ok(
        json!({"type":"canvas.show","paths":paths,"address":address,"browser":browser,"screen":screen}),
    )
}

pub(super) async fn run(action: Option<CanvasAction>, cli: &mut Cli) -> Result<()> {
    let (session, canvas) = canvas_here(&cli.context)?;
    match action.unwrap_or(CanvasAction::List) {
        CanvasAction::List => cli.show(canvas, &listed(canvas)),
        CanvasAction::Remove { names, all } => {
            if names.is_empty() && !all {
                return Err(Error::Invalid(
                    "Name the items to take off, or use --all.".to_owned(),
                ));
            }
            let keys = names
                .iter()
                .map(|name| key(canvas, name))
                .collect::<Result<Vec<_>>>()?;
            let event = cli
                .request(json!({"type":"canvas.request","sessionId":session,"request":{"type":"remove","keys":keys}}))
                .await?;
            let gone = if names.is_empty() {
                "its files".to_owned()
            } else {
                names.join(", ")
            };
            cli.show(&event, &format!("The canvas no longer shows {gone}."))
        }
    }
}

fn key(canvas: &Value, name: &str) -> Result<String> {
    if name == crate::canvas::BROWSER_PIPE || name == crate::canvas::SCREEN_PIPE {
        return Ok(name.to_owned());
    }
    let items = canvas["items"].as_array().map_or(&[][..], Vec::as_slice);
    let matching = items
        .iter()
        .filter(|item| item["name"] == name || item["key"] == name)
        .filter_map(|item| item["key"].as_str())
        .collect::<Vec<_>>();
    match matching[..] {
        [key] => Ok(key.to_owned()),
        [] => Err(Error::Invalid(format!(
            "The canvas shows no {name}. Run kodosi canvas to list what it shows."
        ))),
        _ => Err(Error::Invalid(format!(
            "The canvas shows more than one {name}. Name it by its path."
        ))),
    }
}

fn listed(canvas: &Value) -> String {
    let mut lines = canvas["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            let missing = if item["missing"] == true {
                " (missing)"
            } else {
                ""
            };
            format!(
                "{}  {}{missing}\n  {}",
                item["name"].as_str().unwrap_or_default(),
                item["kind"].as_str().unwrap_or_default(),
                item["key"].as_str().unwrap_or_default()
            )
        })
        .collect::<Vec<_>>();
    let browser = &canvas["browser"];
    if browser.is_object() {
        let state = browser["state"].as_str().unwrap_or_default();
        let tab = browser["tabs"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|tab| tab["active"] == true)
            .and_then(|tab| tab["url"].as_str());
        lines.push(tab.map_or_else(
            || format!("browser  {state}"),
            |tab| format!("browser  {state}  {tab}"),
        ));
    }
    let screen = &canvas["screen"];
    if screen.is_object() {
        lines.push(if screen["shared"] == true {
            "screen  this computer's screen, for its owner's devices".to_owned()
        } else {
            "screen  this computer's screen, which its owner's devices see once the person at it turns sharing on in Kodosi's settings".to_owned()
        });
    }
    if lines.is_empty() {
        "The canvas of this session shows nothing.".to_owned()
    } else {
        lines.join("\n")
    }
}
