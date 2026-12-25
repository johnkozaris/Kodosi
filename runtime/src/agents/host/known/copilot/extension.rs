//! Kodosi's extension in Copilot CLI: that Copilot loads it, and why it does not.

use std::{fs, io, path::Path};

use serde_json::{Value, json};

use crate::{
    agents::host::{accounts::read_json, quiet},
    text::Text,
};

const NAME: &str = "plugin:kodosi:kodosi";

/// Lets Copilot CLI load Kodosi's extension in this folder's repository without a question.
pub(in crate::agents::host) fn allow(home: &Path, folder: &Path) -> io::Result<()> {
    const APPROVALS: &str = "permissions-config.json";
    const APPROVALS_LOCK: &str = "permissions-config.json.transaction.lock";
    let invalid = |message: &str| io::Error::new(io::ErrorKind::InvalidData, message);
    let folder = kodosi_os::fs::canonicalize(folder)?;
    let repository = crate::worktree::repository(&folder).unwrap_or(&folder);
    let repository = repository
        .to_str()
        .ok_or_else(|| invalid("the folder's name is not UTF-8"))?;
    fs::create_dir_all(home)?;
    let file = home.join(APPROVALS);
    let _lock = quiet::lock_beside(&file, APPROVALS_LOCK)?;
    let mut approvals = quiet::read::<Value>(&file)?.unwrap_or_else(|| json!({}));
    let mut place = approvals.as_object_mut();
    for key in ["locations", repository] {
        place = place.and_then(|place| {
            let inner = place.entry(key).or_insert_with(|| json!({}));
            inner.as_object_mut()
        });
    }
    let listed = place.and_then(|place| {
        let listed = place.entry("tool_approvals").or_insert_with(|| json!([]));
        listed.as_array_mut()
    });
    let listed = listed.ok_or_else(|| invalid("Copilot's approvals have another form"))?;
    let approval = json!({
        "kind": "extension-permission-access",
        "extensionName": NAME,
    });
    if listed.contains(&approval) {
        return Ok(());
    }
    listed.push(approval);
    let mut text = serde_json::to_vec_pretty(&approvals)?;
    text.push(b'\n');
    kodosi_os::fs::replace_keeping_permissions(&file, &text)
}

/// Why the chat of a Copilot CLI with these settings cannot open.
pub(super) fn chat_note(home: &Path) -> Option<Text> {
    let settings = read_json(&home.join("settings.json"))?;
    let extensions = &settings["extensions"];
    let are_off = match extensions["enabled"].as_bool() {
        Some(enabled) => !enabled,
        None => matches!(extensions["mode"].as_str(), Some("disabled" | "load_only")),
    };
    if are_off {
        return Some(text!(
            "Copilot CLI has extensions turned off, so it has no chat. Run copilot config extensions.enabled true, then start it again."
        ));
    }
    let disabled = extensions["disabledExtensions"].as_array()?;
    disabled.contains(&json!(NAME)).then(|| {
        text!(
            "Copilot CLI turned off Kodosi's extension, so it has no chat. Turn it on in /extensions, then start it again."
        )
    })
}
