//! The commands for the devices of the account and the power of its computers.

use std::{
    io::{self, IsTerminal as _, Write as _},
    time::Duration,
};

use serde_json::json;

use super::{
    arguments::DeviceAction,
    link::{Cli, Context, only, referred},
    print_json, print_text, render,
};
use crate::{Error, Result};

const WAKE_LIMIT: Duration = Duration::from_mins(2);
const CHECK_WAKE_LIMIT: Duration = Duration::from_mins(4);
const CODE_LIMIT: Duration = Duration::from_mins(11);

pub(super) async fn run(action: DeviceAction, cli: &mut Cli) -> Result<()> {
    let command = match action {
        DeviceAction::List => json!({"type":"devices.refresh"}),
        DeviceAction::Link { code } => return link(cli, code).await,
        DeviceAction::Add => return add(cli).await,
        DeviceAction::CancelLink => json!({"type":"devices.link.cancelSelf"}),
        DeviceAction::Approve { code } => json!({"type":"devices.link.approve","code":code}),
        DeviceAction::Revoke { device } => {
            json!({"type":"devices.revoke","deviceId":id(cli, &device, "device").await?})
        }
        DeviceAction::Sleep { computer: name } => {
            let computer = computer(cli, &name).await?;
            if let Some(warning) = sleep_warning(&cli.context, computer.as_deref()) {
                drop(writeln!(io::stderr().lock(), "{warning}"));
            }
            json!({"type":"power.sleep","computer":computer})
        }
        DeviceAction::Wake { computer } => return wake(cli, &computer, false).await,
        DeviceAction::CheckWake { computer } => return wake(cli, &computer, true).await,
        DeviceAction::KeepAwake { when: None, .. } => {
            let state = cli.context.latest.get("power.state");
            let state = state.cloned().unwrap_or_default();
            return cli.show(&state, &render::keeps_awake(&state));
        }
        DeviceAction::KeepAwake {
            when: Some(when),
            computer: name,
        } => {
            let computer = match name {
                Some(name) => computer(cli, &name).await?,
                None => None,
            };
            json!({"type":"power.keepAwake","keepAwake":when,"computer":computer})
        }
        DeviceAction::Reset => json!({"type":"devices.reset"}),
        DeviceAction::ResetStop => {
            json!({"type":"devices.reset.cancel","resetId":reset_id(cli).await?})
        }
        DeviceAction::RecoveryKey => json!({"type":"devices.recovery.create"}),
        DeviceAction::Recover => json!({"type":"devices.recovery.use","key":recovery_key()?}),
    };
    cli.run(command).await
}

/// The device that a person names, from the list that the host has, else from a new one.
pub(super) async fn id(cli: &mut Cli, reference: &str, kind: &str) -> Result<String> {
    let listed = |context: &Context| {
        let list = context.latest.get("devices.list");
        let devices = list.and_then(|list| list["devices"].as_array());
        let matches = referred(
            devices.into_iter().flatten(),
            ("deviceId", "label"),
            reference,
        );
        only(&matches, kind, reference, "kodosi devices list").map(str::to_owned)
    };
    if let Ok(found) = listed(&cli.context) {
        return Ok(found);
    }
    cli.request(json!({"type":"devices.refresh"})).await?;
    listed(&cli.context)
}

/// Another computer that a person names, or nothing when it is this one.
pub(super) async fn computer(cli: &mut Cli, reference: &str) -> Result<Option<String>> {
    let id = id(cli, reference, "computer").await?;
    let own = cli.context.latest.get("devices.list");
    if own.is_some_and(|list| list["selfDeviceId"] == *id) {
        return Ok(None);
    }
    if online(&cli.context, &id) {
        Ok(Some(id))
    } else {
        Err(Error::Invalid(format!(
            "\"{reference}\" is not online. Open Kodosi or run `kodosi host` there."
        )))
    }
}

fn online(context: &Context, id: &str) -> bool {
    let hosts = context.latest.get("devices.hosts");
    hosts
        .and_then(|hosts| hosts["deviceIds"].as_array())
        .is_some_and(|hosts| hosts.iter().any(|host| host == id))
}

fn sleep_warning(context: &Context, computer: Option<&str>) -> Option<String> {
    let computer = computer?;
    context.latest.get("power.state")?["computers"]
        .as_array()?
        .iter()
        .find(|entry| entry["deviceId"] == computer)?["sleepWarning"]
        .as_str()
        .map(str::to_owned)
}

async fn reset_id(cli: &mut Cli) -> Result<String> {
    cli.request(json!({"type":"devices.refresh"})).await?;
    cli.context
        .latest
        .get("devices.list")
        .and_then(|list| list["reset"]["resetId"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| Error::Invalid("No device asked to start fresh.".to_owned()))
}

async fn link(cli: &mut Cli, code: Option<String>) -> Result<()> {
    let expired = || Error::Other("The code expired. Run `kodosi devices link` again.".into());
    let shown = cli
        .request(json!({"type":"devices.link.startSelf","code":code}))
        .await?;
    let picture = io::stdout().is_terminal();
    cli.show(&shown, &render::link_code(&shown, picture))?;
    let event = tokio::time::timeout(CODE_LIMIT, cli.until("devices.link.selfResolved"))
        .await
        .map_err(|_| expired())??;
    if cli.json {
        return print_json(&event);
    }
    match event["outcome"].as_str() {
        Some("approved") => print_text("This device is approved."),
        Some("expired") => Err(expired()),
        _ => Err(Error::Other("The request was cancelled.".into())),
    }
}

async fn add(cli: &mut Cli) -> Result<()> {
    let shown = cli.request(json!({"type":"devices.link.offer"})).await?;
    cli.show(&shown, &render::add_code(&shown))?;
    let event = tokio::select! {
        event = cli.until("devices.link.offerResolved") => event?,
        stopped = tokio::signal::ctrl_c() => {
            stopped?;
            cli.request(json!({"type":"devices.link.offer.cancel"})).await?;
            return Err(Error::Other("The code no longer works.".into()));
        }
    };
    if cli.json {
        return print_json(&event);
    }
    match (event["outcome"].as_str(), event["message"].as_str()) {
        (Some("approved"), _) => print_text(&format!(
            "{} is approved.",
            event["deviceLabel"].as_str().unwrap_or("The device")
        )),
        (Some("expired"), _) => Err(Error::Other(
            "The code expired. Run `kodosi devices add` again.".into(),
        )),
        (_, Some(reason)) => Err(Error::Other(reason.to_owned())),
        _ => Err(Error::Other("The code no longer works.".into())),
    }
}

async fn wake(cli: &mut Cli, computer: &str, check: bool) -> Result<()> {
    let id = id(cli, computer, "computer").await?;
    let kind = if check { "power.test" } else { "power.wake" };
    cli.request(json!({"type":kind,"deviceId":id})).await?;
    let limit = if check { CHECK_WAKE_LIMIT } else { WAKE_LIMIT };
    let state = tokio::time::timeout(limit, async {
        loop {
            let state = cli.until("power.state").await?;
            let own = state["computers"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|entry| entry["deviceId"] == *id)
                .cloned()
                .unwrap_or_default();
            if own.get("busy").is_none() {
                return Ok::<_, Error>(own);
            }
        }
    })
    .await
    .map_err(|_| Error::Other("The computer did not come back in time.".into()))??;
    let problem = state["problem"].as_str();
    if !online(&cli.context, &id) {
        return Err(Error::Other(
            problem.unwrap_or("The computer did not wake.").to_owned(),
        ));
    }
    if let Some(problem) = problem {
        return Err(Error::Other(problem.to_owned()));
    }
    let words = if check {
        "Kodosi can wake the computer."
    } else {
        "The computer is awake."
    };
    cli.show(&state, words)
}

fn recovery_key() -> Result<String> {
    if io::stdin().is_terminal() {
        let mut prompt = io::stderr().lock();
        write!(prompt, "Recovery key: ")?;
        prompt.flush()?;
    }
    let mut key = String::new();
    io::stdin().read_line(&mut key)?;
    Ok(key.trim().to_owned())
}
