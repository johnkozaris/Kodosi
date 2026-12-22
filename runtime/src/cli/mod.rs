//! The `kodosi` command, for people and for agents.

use std::{
    ffi::OsString,
    io::{self, Write as _},
    path::Path,
};

use clap::{CommandFactory as _, Parser as _};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{Config, Error, HostKind, Result};

mod antigravity;
mod arguments;
mod canvas;
mod desktop;
mod devices;
mod dosi;
mod friends;
mod host;
mod link;
mod meeting;
mod projects;
pub(crate) mod receipt;
mod render;
mod sessions;
mod terminal;

use arguments::{
    Action, AgentAction, Arguments, AuthAction, DeviceAction, DosiAction, FriendAction, HostAction,
    ProviderAction, SkillTopic,
};
use link::{Cli, path};

fn this_session() -> Option<String> {
    std::env::var("KODOSI_SESSION_ID")
        .ok()
        .filter(|id| Uuid::parse_str(id).is_ok())
}

/// What Kodosi and the agents run themselves. The help does not name these.
#[derive(Clone, Copy)]
enum Internal {
    Host,
    Title,
    AgyContext,
}

impl Internal {
    fn of(invocation: &[OsString]) -> Option<Self> {
        match invocation.get(1)?.to_str()? {
            "internal-host" => Some(Self::Host),
            "internal-title" => Some(Self::Title),
            "internal-agy-context" => Some(Self::AgyContext),
            _ => None,
        }
    }

    async fn run(self) -> Result<u8> {
        match self {
            Self::Host => {
                let mut config = Config::load()?;
                config.host = HostKind::Background;
                host::run(config, false).await?;
            }
            Self::Title => antigravity::title().await?,
            Self::AgyContext => antigravity::context()?,
        }
        Ok(0)
    }
}

pub async fn run_with(invocation: Vec<OsString>) -> u8 {
    let (result, json_output) = if let Some(internal) = Internal::of(&invocation) {
        (internal.run().await, false)
    } else {
        let args = match Arguments::try_parse_from(&invocation) {
            Ok(args) => args,
            Err(error) => {
                drop(error.print());
                return u8::try_from(error.exit_code()).unwrap_or(2);
            }
        };
        let json_output = args.json;
        (Box::pin(dispatch(args)).await, json_output)
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            #[cfg(target_os = "linux")]
            if let Error::HostOutdated { pid, .. } = error {
                drop(run_in_host_program(pid, &invocation));
            }
            let message = match error {
                Error::HostOutdated {
                    kind: HostKind::Background,
                    sessions,
                    ..
                } => match sessions {
                    0 => format!("{error} Restart Kodosi to use the update."),
                    1 => format!(
                        "{error} Restart Kodosi to use the update, when its session can end."
                    ),
                    count => format!(
                        "{error} Restart Kodosi to use the update, when its {count} sessions can end."
                    ),
                },
                Error::HostOutdated { .. } => {
                    format!("{error} Stop `kodosi host` in its terminal and start it again.")
                }
                error => error.to_string(),
            };
            if json_output {
                drop(print_json(&json!({"error":message})));
            } else {
                drop(writeln!(io::stderr().lock(), "Kodosi: {message}"));
            }
            1
        }
    }
}

#[cfg(target_os = "linux")]
fn run_in_host_program(pid: u32, invocation: &[OsString]) -> io::Error {
    use std::os::unix::process::CommandExt as _;
    let mut command = std::process::Command::new(format!("/proc/{pid}/exe"));
    if let Some((program, words)) = invocation.split_first() {
        command.arg0(program).args(words);
    }
    command.exec()
}

pub fn is_invocation(args: &[OsString]) -> bool {
    if args
        .first()
        .map(Path::new)
        .and_then(Path::file_name)
        .is_some_and(|name| name == "kodosi")
    {
        return true;
    }
    let Some(first) = args.get(1).and_then(|argument| argument.to_str()) else {
        return false;
    };
    Internal::of(args).is_some()
        || matches!(
            first,
            "--help" | "-h" | "--version" | "-V" | "--json" | "help"
        )
        || Arguments::command()
            .get_subcommands()
            .any(|command| command.get_name() == first)
}

#[cfg(unix)]
async fn run_acp(
    command: Vec<String>,
    model: Option<String>,
    effort: Option<String>,
    mode: Option<String>,
    resume: Option<String>,
    prompt: Option<String>,
) -> Result<u8> {
    let choices = crate::chat::AcpChoices {
        model,
        effort,
        mode,
        resume,
        prompt,
    };
    crate::chat::run_acp(command, choices)
        .await
        .map_err(Error::Text)
}

#[cfg(not(unix))]
fn run_acp(
    _: Vec<String>,
    _: Option<String>,
    _: Option<String>,
    _: Option<String>,
    _: Option<String>,
    _: Option<String>,
) -> std::future::Ready<Result<u8>> {
    std::future::ready(Err(Error::Text(text!(
        "A session's chat follows an agent's server only on macOS and Linux."
    ))))
}

async fn dispatch(args: Arguments) -> Result<u8> {
    let json = args.json;
    if let Action::Acp {
        model,
        effort,
        mode,
        resume,
        prompt,
        command,
    } = args.command
    {
        return run_acp(command, model, effort, mode, resume, prompt).await;
    }
    // clap checks a subcommand's `requires` before propagating a leading global flag.
    if !json
        && matches!(
            args.command,
            Action::Desktop(desktop::Action::Inspect { image: true, .. })
        )
    {
        return Err(Error::Invalid(
            "Use --json with desktop inspect --image.".into(),
        ));
    }
    let mut config = Config::load()?;
    if let Action::Host { action } = args.command {
        match action {
            None => {
                config.host = HostKind::Foreground;
                host::run(config, json).await?;
            }
            Some(HostAction::Stop { force }) => host::stop(&config, force, json).await?,
        }
        return Ok(0);
    }
    if let Some(skill) = skill(&args.command) {
        return print_text(skill).map(|()| 0);
    }
    if matches!(args.command, Action::Desktop(_))
        && this_session().is_none()
        && std::env::var_os(crate::dosi::TOKEN_VARIABLE).is_none()
    {
        return desktop::outside(json);
    }
    if let Some(code) = canvas::without_session(&args.command, &config.data_root).await? {
        return Ok(code);
    }
    refuse_for_dosi(&args.command)?;
    let mut cli = Cli::connect(&config.data_root, json).await?;
    sessions::list(&args.command, &mut cli).await;
    match args.command {
        Action::Desktop(action) => return desktop::run(action, &mut cli).await,
        Action::Show { things } => return canvas::show(&things, &mut cli).await,
        Action::Browser { arguments } => return canvas::browse(&arguments, &mut cli).await,
        Action::Doc { arguments } => return canvas::document(&arguments, &mut cli).await,
        Action::Session(arguments::SessionAction::Wait {
            session,
            until,
            timeout,
        }) => return sessions::wait(&mut cli, &session, &until, timeout).await,
        Action::Session(action) => sessions::run(action, &mut cli, &config.data_root).await,
        Action::Status => cli.show_status(render::status),
        Action::Canvas { action } => canvas::run(action, &mut cli).await,
        Action::Project(arguments) => projects::run(arguments, &mut cli).await,
        Action::Dosi(action) => dosi::run(action, &mut cli).await,
        Action::Devices(action) => devices::run(action, &mut cli).await,
        Action::Friends(action) => cli.run(friends::command(action)).await,
        Action::Meeting(action) => {
            let command = meeting::command(action, &cli.context)?;
            cli.run(command).await
        }
        Action::Agent(action) => cli.run(agent_command(action)?).await,
        Action::Auth(action) => cli.run(auth_command(&action)).await,
        Action::Provider(action) => cli.run(provider_command(action)?).await,
        Action::Skill { .. } | Action::Acp { .. } | Action::Host { .. } => {
            Err(Error::Invalid("unexpected command".into()))
        }
    }
    .map(|()| 0)
}

const fn skill(action: &Action) -> Option<&'static str> {
    Some(match action {
        Action::Skill { topic: None } => crate::agents::SKILL,
        Action::Skill { topic: Some(topic) } => match topic {
            SkillTopic::Context => crate::agents::CONTEXT,
            SkillTopic::Canvas => crate::agents::CANVAS_SKILL,
            SkillTopic::Desktop => crate::agents::DESKTOP_SKILL,
            SkillTopic::Documents => crate::agents::DOCUMENTS_SKILL,
            SkillTopic::Meeting => crate::agents::MEETING_SKILL,
            SkillTopic::Drawing => crate::agents::DRAWING_SKILL,
            SkillTopic::Pencil => crate::agents::PENCIL,
            SkillTopic::Page => crate::agents::PAGE,
        },
        Action::Dosi(DosiAction::Skill) => crate::dosi::SKILL,
        _ => return None,
    })
}

fn refuse_for_dosi(action: &Action) -> Result<()> {
    if std::env::var_os(crate::dosi::TOKEN_VARIABLE).is_none() {
        return Ok(());
    }
    if matches!(
        action,
        Action::Dosi(DosiAction::Say { .. } | DosiAction::Stop)
    ) {
        return Err(Error::Invalid(
            "Dosi answers in its own conversation; it does not send itself messages or stop itself."
                .to_owned(),
        ));
    }
    if guarded(action) {
        return Err(Error::Invalid(
            "Dosi does not sign in or out, change devices, use recovery keys or trust friends. Ask the person to do it in Kodosi.".to_owned(),
        ));
    }
    Ok(())
}

const fn guarded(action: &Action) -> bool {
    matches!(
        action,
        Action::Auth(AuthAction::Login | AuthAction::Logout | AuthAction::DeleteAccount)
            | Action::Devices(
                DeviceAction::Link { .. }
                    | DeviceAction::Add
                    | DeviceAction::CancelLink
                    | DeviceAction::Approve { .. }
                    | DeviceAction::Revoke { .. }
                    | DeviceAction::Reset
                    | DeviceAction::ResetStop
                    | DeviceAction::RecoveryKey
                    | DeviceAction::Recover
            )
            | Action::Friends(FriendAction::Trust { .. } | FriendAction::Verify { .. })
    )
}

fn agent_command(action: AgentAction) -> Result<Value> {
    Ok(match action {
        AgentAction::List => json!({"type":"provider.agents"}),
        AgentAction::Models { agent } => {
            json!({"type":"provider.agentModels","agent":agent_name(&agent)?,"ask":true})
        }
        AgentAction::Usage => json!({"type":"provider.usage"}),
    })
}

fn agent_name(agent: &str) -> Result<&'static str> {
    crate::agents::Agent::named(agent)
        .map(crate::agents::Agent::name)
        .ok_or_else(|| {
            Error::Invalid(format!(
                "Kodosi knows these agents: {}.",
                crate::agents::Agent::ALL
                    .map(crate::agents::Agent::name)
                    .join(", ")
            ))
        })
}

fn auth_command(action: &AuthAction) -> Value {
    json!({"type":match action {
        AuthAction::Login => "auth.login.start",
        AuthAction::Logout => "auth.logout",
        AuthAction::DeleteAccount => "auth.deleteAccount",
    }})
}

fn provider_command(action: ProviderAction) -> Result<Value> {
    Ok(match action {
        ProviderAction::Inspect {
            provider,
            directory,
        } => {
            let directory = directory.as_deref().map(path).transpose()?;
            json!({"type":"provider.inspect","provider":provider,"workingDirectory":directory})
        }
        ProviderAction::History {
            provider,
            directory,
            cursor,
        } => {
            json!({"type":"provider.discoverConversations","cursor":cursor,"provider":provider,"workingDirectory":path(&directory)?})
        }
        ProviderAction::Read {
            provider,
            conversation,
            directory,
            before_byte,
        } => {
            json!({"type":"provider.readConversation","beforeByte":before_byte,"provider":provider,"nativeConversationId":conversation,"workingDirectory":path(&directory)?})
        }
    })
}

fn output(value: &impl serde::Serialize, json: bool, text: &str) -> Result<()> {
    if json {
        print_json(value)
    } else {
        print_text(text)
    }
}

fn print_text(text: &str) -> Result<()> {
    let mut output = io::stdout().lock();
    output.write_all(text.as_bytes())?;
    output.write_all(b"\n")?;
    Ok(())
}

fn print_json(value: &impl serde::Serialize) -> Result<()> {
    let mut output = io::stdout().lock();
    serde_json::to_writer_pretty(&mut output, value)?;
    output.write_all(b"\n")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dosi_can_inspect_devices_but_cannot_approve_one_or_change_identity() {
        let permitted = |command: &str| {
            let args = Arguments::try_parse_from(command.split_whitespace()).unwrap();
            !guarded(&args.command)
        };
        assert!(permitted("kodosi --json devices list"));
        for command in [
            "kodosi devices approve 1234",
            "kodosi devices recover",
            "kodosi devices reset",
            "kodosi friends trust robin",
            "kodosi friends verify robin invite",
            "kodosi auth delete-account",
        ] {
            assert!(!permitted(command), "{command}");
        }
    }
}
