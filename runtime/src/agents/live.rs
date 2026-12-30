//! What of an agent can change while it runs.

use serde::{Deserialize, Serialize};

use super::SessionFace;
use super::{Agent, Output, Permissions};

/// In place of an effort: the agent works with its usual one again.
pub(crate) const USUAL_EFFORT: &str = "auto";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<Permissions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Output>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast: Option<bool>,
}

impl AgentSettings {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub fn is_valid(&self) -> bool {
        [&self.model, &self.effort, &self.context]
            .into_iter()
            .flatten()
            .all(|value| is_value(value))
    }

    #[must_use]
    pub fn changed(&self, change: &Self) -> Self {
        let of_model =
            |changed: &Option<String>, current: &Option<String>| match (&change.model, changed) {
                (_, Some(value)) => Some(value.clone()),
                (Some(_), None) => None,
                (None, None) => current.clone(),
            };
        Self {
            model: change.model.clone().or_else(|| self.model.clone()),
            effort: of_model(&change.effort, &self.effort),
            context: of_model(&change.context, &self.context),
            permissions: change.permissions.or(self.permissions),
            output: change.output.or(self.output),
            fast: change.fast.or(self.fast),
        }
    }

    /// The same with what the agent says that it runs. Copilot reports its model, effort, context
    /// window and permissions as they are, including when an effort or context window is cleared.
    #[must_use]
    pub fn ran(&self, agent: Agent, runs: &Self) -> Self {
        let Some(model) = &runs.model else {
            return self.clone();
        };
        if agent == Agent::Copilot {
            return Self {
                model: Some(model.clone()),
                effort: runs.effort.clone(),
                context: runs.context.clone(),
                permissions: runs.permissions.or(self.permissions),
                ..self.clone()
            };
        }
        let same_model = self.model.as_ref() == Some(model);
        let effort = runs.effort.clone().or_else(|| self.effort.clone());
        Self {
            model: Some(model.clone()),
            effort: effort.filter(|effort| effort != USUAL_EFFORT),
            context: runs
                .context
                .clone()
                .or_else(|| self.context.clone().filter(|_| same_model)),
            permissions: runs.permissions.or(self.permissions),
            fast: runs.fast.or(self.fast),
            ..self.clone()
        }
    }
}

pub(crate) fn live_of(
    program: Option<&str>,
    face: Option<SessionFace>,
    settings: Option<&AgentSettings>,
) -> Option<AgentLive> {
    program
        .and_then(Agent::named)
        .map(|agent| agent.live_in(face, settings.and_then(|settings| settings.permissions)))
        .filter(|live| !live.is_empty())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentLive {
    pub model: bool,
    pub effort: bool,
    pub context: bool,
    pub fast: bool,
    pub permissions: Vec<Permissions>,
    pub keeps: bool,
}

impl AgentLive {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

impl Agent {
    pub(crate) fn live_in(
        self,
        face: Option<SessionFace>,
        permissions: Option<Permissions>,
    ) -> AgentLive {
        let mut live = self.live();
        match self {
            Self::Copilot if face.is_some() => {
                live.effort = true;
                live.context = true;
            }
            Self::Antigravity
                if face == Some(SessionFace::Chat)
                    && permissions != Some(Permissions::Unrestricted) =>
            {
                live.permissions = vec![Permissions::Ask, Permissions::Auto];
            }
            _ => {}
        }
        live
    }

    pub fn live(self) -> AgentLive {
        match self {
            Self::Claude => AgentLive {
                model: true,
                effort: true,
                fast: true,
                keeps: true,
                ..AgentLive::default()
            },
            Self::Codex => AgentLive {
                model: true,
                effort: true,
                fast: true,
                permissions: vec![Permissions::Ask, Permissions::Auto],
                ..AgentLive::default()
            },
            Self::Copilot => AgentLive {
                model: true,
                permissions: Permissions::ALL.to_vec(),
                ..AgentLive::default()
            },
            Self::Cursor => AgentLive {
                permissions: vec![Permissions::Ask, Permissions::Unrestricted],
                ..AgentLive::default()
            },
            Self::Opencode => AgentLive::default(),
            Self::Antigravity => AgentLive {
                model: true,
                effort: true,
                ..AgentLive::default()
            },
        }
    }
}

pub(super) fn is_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-/:@+[]".contains(&byte))
}
