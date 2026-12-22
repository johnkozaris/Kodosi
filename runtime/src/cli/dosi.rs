use std::{
    collections::BTreeSet,
    io::{self, Write as _},
    path::PathBuf,
    time::Duration,
};

use serde_json::{Value, json};

use super::{
    arguments::DosiAction,
    link::{Cli, Context},
    print_json, print_text,
};
use crate::{
    Error, Result,
    dosi::{DosiBody, DosiItem, DosiTone, DosiToolStatus},
};

pub(super) async fn run(action: DosiAction, cli: &mut Cli) -> Result<()> {
    let command = match action {
        DosiAction::Skill => return Err(Error::Invalid("unexpected command".to_owned())),
        DosiAction::Search { words } => json!({"type":"dosi.search","words":words}),
        DosiAction::Read { id } => json!({"type":"dosi.read","itemId":id}),
        DosiAction::Say {
            text,
            files,
            timeout,
        } => {
            let files = files
                .into_iter()
                .map(std::path::absolute)
                .collect::<io::Result<Vec<_>>>()?;
            return say(cli, &text, &files, timeout).await;
        }
        DosiAction::Show => return show(cli).await,
        DosiAction::Stop => json!({"type":"dosi.stop"}),
        DosiAction::Ask {
            question,
            options,
            multiple,
            session,
        } => {
            let token = std::env::var(crate::dosi::TOKEN_VARIABLE).map_err(|_| {
                Error::Invalid(
                    "Only Dosi in the Kodosi app asks with buttons. Ask in your answer.".to_owned(),
                )
            })?;
            let session = session
                .map(|reference| cli.context.session_id(&reference).map(|id| id.to_string()))
                .transpose()?;
            let (options, keys) = choices(options, session.is_some());
            json!({"type":"dosi.ask","token":token,"question":question,"options":options,"keys":keys,"multiple":multiple,"terminal":session})
        }
    };
    cli.run(command).await
}

fn choices(options: Vec<String>, typed: bool) -> (Vec<String>, Vec<String>) {
    let (labels, keys): (Vec<_>, Vec<_>) = options
        .into_iter()
        .map(|option| match option.rsplit_once('=') {
            Some((label, keys)) if typed && !label.trim().is_empty() => {
                (label.trim().to_owned(), keys.trim().to_owned())
            }
            _ => (option.clone(), option),
        })
        .unzip();
    let keys = if labels == keys { Vec::new() } else { keys };
    (labels, keys)
}

async fn say(cli: &mut Cli, text: &str, files: &[PathBuf], seconds: u64) -> Result<()> {
    let text = text.trim();
    cli.request(json!({"type":"dosi.send","text":text,"files":files}))
        .await?;
    let mut shown = BTreeSet::new();
    tokio::time::timeout(Duration::from_secs(seconds), async {
        loop {
            let event = cli.next().await?;
            match event["type"].as_str() {
                Some("dosi.item") => {
                    let Ok(item) = serde_json::from_value::<DosiItem>(event["item"].clone()) else {
                        continue;
                    };
                    let mine =
                        matches!(&item.body, DosiBody::Person { text: said, .. } if said == text);
                    if mine || !settled(&item.body) || !shown.insert(item.id.clone()) {
                        continue;
                    }
                    if cli.json {
                        print_json(&event)?;
                    } else if let Some(line) = line(&item.body) {
                        writeln!(io::stdout().lock(), "{line}")?;
                    }
                }
                Some("dosi.snapshot") if answered(&event["dosi"], text) => return Ok(()),
                _ => {}
            }
        }
    })
    .await
    .map_err(|_| {
        Error::Other(format!(
            "Timed out after {seconds}s; Dosi continues working in Kodosi."
        ))
    })?
}

async fn show(cli: &mut Cli) -> Result<()> {
    let connecting = |context: &Context| {
        context
            .latest
            .get("dosi.snapshot")
            .is_none_or(|event| event["dosi"]["state"] == "connecting")
    };
    if connecting(&cli.context) {
        drop(
            tokio::time::timeout(Duration::from_secs(10), async {
                while connecting(&cli.context) {
                    cli.next().await?;
                }
                Ok::<_, Error>(())
            })
            .await,
        );
    }
    let snapshot = cli
        .context
        .latest
        .get("dosi.snapshot")
        .map(|event| event["dosi"].clone())
        .ok_or_else(|| Error::Other("Dosi is off on this computer.".into()))?;
    if cli.json {
        return print_json(&snapshot);
    }
    let items: Vec<DosiItem> = serde_json::from_value(snapshot["items"].clone())?;
    let lines = items
        .iter()
        .filter_map(|item| line(&item.body))
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return print_text("Dosi's conversation is empty.");
    }
    print_text(&lines.join("\n"))
}

fn answered(snapshot: &Value, text: &str) -> bool {
    matches!(snapshot["state"].as_str(), Some("idle" | "unavailable"))
        && !snapshot["queued"]
            .as_array()
            .is_some_and(|queued| queued.iter().any(|waiting| waiting["text"] == text))
}

const fn settled(body: &DosiBody) -> bool {
    !matches!(
        body,
        DosiBody::Text { live: true, .. }
            | DosiBody::Reasoning { live: true, .. }
            | DosiBody::Tool {
                status: DosiToolStatus::Running,
                ..
            }
    )
}

fn line(body: &DosiBody) -> Option<String> {
    Some(match body {
        DosiBody::Person { text, attachments } => format!(
            "You: {}",
            crate::dosi::DosiAttachment::words(text, attachments)
        ),
        DosiBody::Text { text, .. } => format!("Dosi: {text}"),
        DosiBody::Tool { status, .. } => {
            let failed = if *status == DosiToolStatus::Failed {
                " (failed)"
            } else {
                ""
            };
            format!("  · {}{failed}", body.deed()?)
        }
        DosiBody::Question {
            question,
            options,
            answer,
            ..
        } => match answer {
            Some(answer) if !answer.is_empty() => format!(
                "Dosi asks: {question} [{}] Answer: {}",
                options.join(" / "),
                answer.join(", ")
            ),
            _ => format!("Dosi asks: {question} [{}]", options.join(" / ")),
        },
        DosiBody::Notice { tone, text } => match (tone, text) {
            (DosiTone::Stopped, _) => "(Stopped)".to_owned(),
            (DosiTone::Fresh, _) => {
                "(After a long silence, Dosi's agent starts fresh here.)".to_owned()
            }
            (DosiTone::SignIn, Some(reason)) => format!("(Sign in to the agent: {reason})"),
            (DosiTone::Unsent, Some(reason)) => format!("({reason})"),
            (_, Some(reason)) => format!("(Failed: {reason})"),
            (_, None) => "(Failed)".to_owned(),
        },
        DosiBody::Reasoning { .. } => return None,
    })
}
