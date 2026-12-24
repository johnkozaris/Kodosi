//! The commands that ask the agents of this computer: their accounts and models, how much of its
//! plan each account used, and their saved conversations.

use serde_json::{Value, json};

use super::{
    arguments::{AgentAction, ProviderAction},
    link::{Cli, Context, path},
    render::{countdown, rows, text},
};
use crate::{Error, Result, agents::Agent};

pub(super) async fn run(action: AgentAction, cli: &mut Cli) -> Result<()> {
    let look = match &action {
        AgentAction::List => json!({"asked":true}),
        AgentAction::Models { agent } => json!({"asked":true,"models":[named(agent)?]}),
        AgentAction::Usage => json!({"asked":true,"usage":true}),
    };
    let answer = cli
        .request(json!({"type":"agents.read","look":look}))
        .await?;
    let (words, answer) = told(action, answer)?;
    cli.show(&answer, &words)
}

/// The words for a person, and the answer for a script with what it asked for at the top. The host answers with
/// one value, named like the list in it, and for the models of one agent with all agents.
fn told(action: AgentAction, mut answer: Value) -> Result<(String, Value)> {
    let shown = answer["agents"].take();
    let (words, top) = match action {
        AgentAction::List => (listed(&shown), shown),
        AgentAction::Usage => (usage(&shown), shown),
        AgentAction::Models { agent } => {
            let offer = rows(&shown, "agents").find(|info| !info["models"].is_null());
            let offer = &offer.unwrap_or_default()["models"];
            let top =
                json!({"agent":named(&agent)?,"models":offer["models"],"efforts":offer["efforts"]});
            (models(offer), top)
        }
    };
    if let (Some(answer), Value::Object(top)) = (answer.as_object_mut(), top) {
        answer.remove("agents");
        answer.extend(top);
    }
    Ok((words, answer))
}

/// The saved conversations of an agent, as JSON also for a person.
pub(super) async fn conversations(action: ProviderAction, cli: &mut Cli) -> Result<()> {
    let command = match action {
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
    };
    let words =
        |event: &Value, _: &Context| serde_json::to_string_pretty(event).unwrap_or_default();
    cli.run(command, words).await
}

pub(super) fn named(agent: &str) -> Result<&'static str> {
    let known = Agent::named(agent).map(Agent::name);
    known.ok_or_else(|| {
        let names = Agent::ALL.map(Agent::name).join(", ");
        Error::Invalid(format!("Kodosi knows these agents: {names}."))
    })
}

fn listed(result: &Value) -> String {
    let agents = rows(result, "agents").map(|info| {
        let agent = text(info, "agent");
        let label = Agent::named(&agent).map_or("Agent", Agent::label);
        if info["installed"] != true {
            let install = text(info, "install");
            return format!("{agent}  {label}: not installed. Install: {install}");
        }
        let accounts = rows(info, "accounts").map(|account| {
            let name = text(account, "name");
            match account["identity"].as_str() {
                Some(identity) => format!("{name} ({identity})"),
                None => name,
            }
        });
        let mut parts = vec![format!(
            "accounts {}",
            accounts.collect::<Vec<_>>().join(", ")
        )];
        for key in ["permissions", "outputs"] {
            let values: Vec<_> = rows(info, key).filter_map(Value::as_str).collect();
            if !values.is_empty() {
                parts.push(format!("{key} {}", values.join(", ")));
            }
        }
        if info["fast"] == true {
            parts.push("fast on, off".to_owned());
        }
        let last = chosen(&result["choice"], &agent);
        if !last.is_empty() {
            parts.push(format!("last choice {last}"));
        }
        format!("{agent}  {label}: {}", parts.join("; "))
    });
    agents.collect::<Vec<_>>().join("\n")
}

fn chosen(choice: &Value, agent: &str) -> String {
    let pick = rows(choice, "picks").find(|pick| pick["agent"] == agent);
    let pick = pick.unwrap_or_default();
    let mut chosen: Vec<_> = [
        "account",
        "model",
        "effort",
        "context",
        "permissions",
        "output",
    ]
    .into_iter()
    .filter_map(|key| pick[key].as_str())
    .collect();
    chosen.extend((pick["fast"] == true).then_some("fast"));
    chosen.extend((pick["chat"] == true).then_some("opens in chat"));
    chosen.join(", ")
}

fn models(result: &Value) -> String {
    let named = |model: &Value| match (text(model, "id"), text(model, "label")) {
        (id, name) if name == id => id,
        (id, name) => format!("{id} ({name})"),
    };
    let detail = |model: &Value| {
        let efforts: Vec<_> = rows(model, "efforts").filter_map(Value::as_str).collect();
        let contexts = rows(model, "contexts").map(|context| {
            let more = if context["costsMore"] == true {
                ", costs more"
            } else {
                ""
            };
            format!("{} ({}{more})", text(context, "id"), text(context, "label"))
        });
        let contexts: Vec<_> = contexts.collect();
        let mut parts = Vec::new();
        if !efforts.is_empty() {
            parts.push(format!("efforts {}", efforts.join(", ")));
        }
        if !contexts.is_empty() {
            parts.push(format!("context windows {}", contexts.join(", ")));
        }
        parts.join("; ")
    };
    let list = |items: Vec<String>| {
        if items.is_empty() {
            "none".to_owned()
        } else {
            items.join(", ")
        }
    };
    let models = rows(result, "models");
    let models = if models.clone().all(|model| detail(model).is_empty()) {
        list(models.map(named).collect())
    } else {
        let lines = models.map(|model| match (named(model), detail(model)) {
            (name, detail) if detail.is_empty() => format!("\n  {name}"),
            (name, detail) => format!("\n  {name}: {detail}"),
        });
        lines.collect()
    };
    let efforts = rows(result, "efforts").filter_map(Value::as_str);
    let efforts = list(efforts.map(str::to_owned).collect());
    format!("Models: {models}\nEfforts: {efforts}")
}

fn usage(result: &Value) -> String {
    let now = crate::identity::now_ms();
    let limit = |limit: &Value| {
        let level = match limit["level"].as_str() {
            Some("near") => Some("near the limit".to_owned()),
            Some("reached") => Some("limit reached".to_owned()),
            _ => None,
        };
        let left = limit["resetsAtMs"]
            .as_u64()
            .and_then(|resets| resets.checked_sub(now));
        let reset = left.filter(|left| *left > 0);
        let reset = reset.map(|left| format!("resets in {}", countdown(left)));
        let notes: Vec<_> = level.into_iter().chain(reset).collect();
        let used = format!("{} {}%", window(limit), limit["used"]);
        if notes.is_empty() {
            used
        } else {
            format!("{used} ({})", notes.join(", "))
        }
    };
    let mut accounts = Vec::new();
    for info in rows(result, "agents") {
        for account in rows(info, "accounts") {
            let limits: Vec<_> = rows(&account["usage"], "limits").map(limit).collect();
            if !limits.is_empty() {
                let (agent, name) = (text(info, "agent"), text(account, "name"));
                accounts.push(format!("{agent}  {name}: {}", limits.join(", ")));
            }
        }
    }
    if accounts.is_empty() {
        "No signed-in account reports plan limits.".to_owned()
    } else {
        accounts.join("\n")
    }
}

fn window(limit: &Value) -> String {
    let scope = limit["scope"].as_str();
    let period = match limit["minutes"].as_u64() {
        None => return scope.unwrap_or("month").to_owned(),
        Some(1440) => "day".to_owned(),
        Some(10080) => "week".to_owned(),
        Some(minutes) if minutes % 1440 == 0 => format!("{}d", minutes / 1440),
        Some(minutes) if minutes % 60 == 0 => format!("{}h", minutes / 60),
        Some(minutes) => format!("{minutes}m"),
    };
    match scope {
        Some(name) => format!("{name} · {period}"),
        None => period,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_reads_what_it_asked_for_at_the_top_of_the_answer() {
        let answer = || {
            json!({"type":"command.result","operation":"agents.read","requestId":"r","agents":{
                "agents":[
                    {"agent":"claude","installed":true,"accounts":[{"name":"default"}],
                     "models":{"models":[{"id":"opus"}],"efforts":["high"]}},
                    {"agent":"codex","installed":false,"install":"npm","models":null}],
                "choice":{"agent":"claude","picks":[]},"revision":3}})
        };
        let (_, listed) = told(AgentAction::List, answer()).unwrap();
        assert_eq!(listed["agents"][0]["accounts"][0]["name"], "default");
        assert_eq!(listed["agents"][1]["install"], "npm");
        assert_eq!(listed["choice"]["agent"], "claude");
        assert_eq!(
            (&listed["revision"], &listed["requestId"]),
            (&json!(3), &json!("r"))
        );

        let models = AgentAction::Models {
            agent: "claude".to_owned(),
        };
        let (_, models) = told(models, answer()).unwrap();
        let expected = json!({"type":"command.result","operation":"agents.read","requestId":"r",
            "agent":"claude","models":[{"id":"opus"}],"efforts":["high"]});
        assert_eq!(models, expected);
    }
}
