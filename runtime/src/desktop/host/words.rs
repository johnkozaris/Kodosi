//! What the owner said, and the control that it means.

use std::{collections::HashMap, time::Duration};

use ::desktop::{Action, Direction};
use tokio::time::Instant;

use super::{super::LiveKind, short};
use crate::desktop::{DesktopCode as Code, DesktopState as State, LiveControl};

pub(super) const FRESH: Duration = Duration::from_secs(8);

impl LiveControl {
    fn supports(&self, change: &Action) -> bool {
        match change {
            Action::Point { .. } => true,
            Action::Click { expect_ref: None } => {
                matches!(self.kind, LiveKind::Button | LiveKind::Toggle)
            }
            Action::Set { value } => {
                self.kind == LiveKind::Toggle && matches!(value.as_str(), "checked" | "unchecked")
            }
            Action::Type { .. } => self.kind == LiveKind::Field,
            Action::Scroll { .. } => self.kind == LiveKind::Scroll,
            _ => false,
        }
    }
}

fn live_controls(controls: &[::desktop::Control]) -> Vec<LiveControl> {
    let mut items = Vec::new();
    let mut counts = HashMap::<String, u32>::new();
    for c in controls {
        let role = c.role.to_ascii_lowercase();
        let label = c.label.trim();
        if c.read_only || label.len() > 160 || !short(label) {
            continue;
        }
        let kind = match role.trim_start_matches("ax") {
            role if ::desktop::is_toggle(role) => LiveKind::Toggle,
            "button" | "radio button" | "radiobutton" | "tab" | "tabitem" | "menu item"
            | "menuitem" | "popupbutton" | "link" => LiveKind::Button,
            "textfield" | "text field" | "textarea" | "text area" | "searchfield" | "edit" => {
                LiveKind::Field
            }
            "scrollarea" | "scroll area" | "list" | "table" | "outline" => LiveKind::Scroll,
            _ => continue,
        };
        let name = normalized(label);
        if c.enabled != Some(false) {
            items.push(LiveControl {
                reference: c.reference.clone(),
                label: label.to_owned(),
                kind,
            });
        }
        *counts.entry(name).or_default() += 1;
    }
    items.retain(|item| counts.get(&normalized(&item.label)) == Some(&1));
    items.truncate(64);
    items
}

pub(super) fn rebind(
    controls: &[::desktop::Control],
    chosen: &LiveControl,
) -> Result<LiveControl, Code> {
    live_controls(controls)
        .into_iter()
        .find(|item| {
            item.label == chosen.label
                && item.kind == chosen.kind
                && controls
                    .iter()
                    .any(|c| c.reference == item.reference && c.follows(&chosen.reference))
        })
        .ok_or(Code::StaleView)
}

fn normalized(words: &str) -> String {
    words
        .trim()
        .trim_end_matches(['.', '!', '。', '！', '?', '？'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn instruction(words: &str) -> Option<(Action, String)> {
    let words = words.trim();
    let text = normalized(words);
    let after = |prefixes: &[&str]| {
        prefixes
            .iter()
            .find_map(|prefix| text.strip_prefix(prefix))
            .map(|name| name.strip_prefix("the ").unwrap_or(name))
    };
    let (change, name) = if text.starts_with("type ") {
        let split = words.to_ascii_lowercase().rfind(" into ")?;
        let value = words.get(5..split)?.trim();
        let field = normalized(&words[split + 6..]);
        if value.is_empty() || field.is_empty() {
            return None;
        }
        return Some((Action::Type { text: value.into() }, field));
    } else if let Some(name) = after(&[
        "where is ",
        "where’s ",
        "where's ",
        "show me ",
        "show ",
        "point to ",
        "highlight ",
        "find ",
    ]) {
        (Action::Point { note: None }, name)
    } else if words.ends_with(['?', '？']) {
        (Action::Point { note: None }, text.as_str())
    } else if let Some(name) = after(&["turn on ", "enable ", "check "]) {
        (
            Action::Set {
                value: "checked".into(),
            },
            name,
        )
    } else if let Some(name) = after(&["turn off ", "disable ", "uncheck "]) {
        (
            Action::Set {
                value: "unchecked".into(),
            },
            name,
        )
    } else if let Some(rest) = after(&["turn "]) {
        let (name, value) = rest.rsplit_once(' ')?;
        let value = match value {
            "on" => "checked",
            "off" => "unchecked",
            _ => return None,
        };
        (
            Action::Set {
                value: value.into(),
            },
            name,
        )
    } else if let Some(rest) = after(&["scroll "]) {
        let direction = match rest {
            "up" => Direction::Up,
            "down" => Direction::Down,
            "left" => Direction::Left,
            "right" => Direction::Right,
            _ => return None,
        };
        return Some((
            Action::Scroll {
                direction,
                amount: 3,
            },
            String::new(),
        ));
    } else {
        (
            Action::Click { expect_ref: None },
            after(&["click ", "press ", "tap ", "select "]).unwrap_or(&text),
        )
    };
    short(name).then(|| (change, name.to_owned()))
}

pub(super) struct Proposal {
    at: Instant,
    pub(super) change: Action,
    pub(super) controls: Vec<LiveControl>,
    target: Option<String>,
}

impl Proposal {
    pub(super) fn expired(&self) -> bool {
        self.at.elapsed() > FRESH
    }

    pub(super) fn control(&self, reference: &str) -> Option<&LiveControl> {
        self.controls
            .iter()
            .find(|control| control.reference == reference && control.supports(&self.change))
    }

    pub(super) fn new(
        words: &str,
        previous: Option<&LiveControl>,
        view: &[::desktop::Control],
    ) -> Option<Self> {
        let (change, name) = instruction(words)?;
        let referring = matches!(name.as_str(), "it" | "this" | "that" | "that one");
        let mut controls = if referring {
            vec![rebind(view, previous?).ok()?]
        } else {
            live_controls(view)
        };
        controls.retain(|c| c.supports(&change));
        let mut target = None;
        if referring || name.is_empty() {
            if controls.len() != 1 {
                return None;
            }
        } else if let Some(exact) = controls.iter().position(|c| normalized(&c.label) == name) {
            controls = vec![controls.swap_remove(exact)];
        } else if view.iter().any(|c| normalized(&c.label) == name) {
            return None;
        } else {
            target = Some(name);
        }
        (!controls.is_empty()).then(|| Self {
            at: Instant::now(),
            change,
            controls,
            target,
        })
    }

    pub(super) fn present(&self, state: &mut State) {
        if self.target.is_none() {
            state.choice = self.controls.first().map(|c| c.reference.clone());
        }
        state.target.clone_from(&self.target);
        state.controls.clone_from(&self.controls);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn controls(rows: Value) -> Vec<::desktop::Control> {
        serde_json::from_value(rows).unwrap()
    }

    #[test]
    fn what_the_owner_said_never_acts_on_another_control() {
        let mut view = controls(json!([
            {"ref":"grant-1-1-0","label":"Show icons","role":"AXCheckBox","actions":["press"]},
            {"ref":"grant-1-1-1","label":"Play","role":"AXButton","actions":["press"]}
        ]));
        let point = Proposal::new("Where is Show icons?", None, &view).unwrap();
        assert_eq!(point.change, Action::Point { note: None });
        let last = point.controls.first();
        assert!(Proposal::new("Turn it on.", last, &view).is_none());
        view[0].reference = "grant-2-1-0".into();
        let on = Proposal::new("Turn it on.", last, &view).unwrap();
        assert_eq!(on.controls[0].reference, "grant-2-1-0");
        assert!(Proposal::new("Turn on Play", None, &view).is_none());
        assert!(Proposal::new("Click that", None, &view).is_none());
        view[0].reference = "grant-2-2-0".into();
        assert!(
            Proposal::new("Turn it off", last, &view).is_none(),
            "a new row"
        );
        view[0].reference = "grant-2-1-0".into();
        view[0].label = "Auto-play".into();
        assert!(
            Proposal::new("Turn it off", last, &view).is_none(),
            "a new name"
        );
    }

    #[test]
    fn the_matcher_gets_no_typed_content_no_field_content_and_no_ambiguous_name() {
        let view = controls(json!([
            {"ref":"a","label":"Title","role":"AXTextField","value":"Personal text","actions":["type"]},
            {"ref":"b","label":"Play","role":"AXButton","actions":["press"]},
            {"ref":"c","label":"PLAY.","role":"AXButton","actions":["press"],"enabled":false},
            {"ref":"d","label":"Next","role":"button","actions":["press"],"enabled":false},
            {"ref":"e","label":"Save","role":"AXButton","actions":["press"]}
        ]));
        let labels: Vec<_> = live_controls(&view).into_iter().map(|c| c.label).collect();
        assert_eq!(labels, ["Title", "Save"]);
        assert!(Proposal::new("Play", None, &view).is_none());
        assert!(Proposal::new("Type My Draft", None, &view).is_none());
        let edit = Proposal::new("Type My Draft into heading", None, &view).unwrap();
        let mut reply = State::default();
        edit.present(&mut reply);
        assert_eq!(reply.target.as_deref(), Some("heading"));
        assert!(reply.choice.is_none());
        let shown = serde_json::to_string(&reply).unwrap();
        assert!(!shown.contains("My Draft") && !shown.contains("Personal"));
    }
}
