//! The commands that record a meeting.

use clap::Subcommand;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    link::{Cli, Context},
    render::{rows, text},
};
use crate::{
    Error, Result,
    agents::Agent,
    protocol::{MeetingAction, MeetingTarget},
};

#[derive(Subcommand)]
pub(super) enum Action {
    /// List available call apps. Use room for the microphone alone or all for all Mac audio.
    Sources,
    /// Start a visible recording. The transcript opens on this session's canvas.
    Start {
        /// An app name from `kodosi meeting sources`, room, or all.
        source: String,
        /// The person confirmed that everyone speaking knows about the transcript.
        #[arg(long, required = true)]
        everyone_knows: bool,
        /// Keep the transcript without asking the agent to write notes.
        #[arg(long)]
        no_notes: bool,
    },
    /// Show the recording state and live transcript path.
    Status,
    /// Stop this session's recording and finish the transcript.
    Stop,
}

pub(super) async fn run(action: Action, cli: &mut Cli) -> Result<()> {
    let target = if let Some(id) = super::this_session() {
        let context = &cli.context;
        let id = Uuid::parse_str(&id).map_err(|_| Error::Stale)?;
        let program = context.session(id)?["program"].as_str();
        let agent = program
            .and_then(Agent::named)
            .ok_or_else(|| Error::Invalid(crate::agents::NO_RUNNING_AGENT.into()))?;
        Some(MeetingTarget {
            session_id: id.to_string(),
            incarnation_id: context.incarnation(id)?.to_owned(),
            agent,
        })
    } else if std::env::var_os(crate::dosi::TOKEN_VARIABLE).is_some() {
        None
    } else {
        return Err(Error::Invalid(
            "Run this in an agent session or Dosi on this Mac.".into(),
        ));
    };
    let action = match action {
        Action::Sources => MeetingAction::Sources,
        Action::Start {
            source,
            everyone_knows,
            no_notes,
        } => MeetingAction::Start {
            source,
            everyone_knows,
            notes: !no_notes,
        },
        Action::Status => MeetingAction::Status,
        Action::Stop => MeetingAction::Stop,
    };
    let command = json!({"type":"meeting.control","target":target,"action":action});
    let words = |event: &Value, _: &Context| report(&event["report"]);
    cli.run(command, words).await
}

fn report(report: &Value) -> String {
    match report["state"].as_str() {
        Some("sources") => {
            let apps = rows(report, "apps").filter_map(Value::as_str);
            let sources = ["room", "all"].into_iter().chain(apps);
            sources.collect::<Vec<_>>().join("\n")
        }
        Some("preparing") => "Preparing to record. Check with `kodosi meeting status`.".to_owned(),
        Some("recording") => format!(
            "Recording {}.\nTranscript: {}",
            text(report, "source"),
            text(report, "file"),
        ),
        Some("stopping") => "Stopping and finishing the transcript.".to_owned(),
        Some("off") => "Not recording.".to_owned(),
        _ => report.to_string(),
    }
}
