//! What Kodosi puts beside the agents: a note that they run in Kodosi, its manuals, and the
//! plugins with which each agent finds them.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::{Value, json};

use super::{Launch, Launcher, quiet};
use crate::{agents::Agent, skills, text::Text};

pub(crate) const CONTEXT_VARIABLE: &str = "KODOSI_AGENT_CONTEXT";
/// The server that Codex works with in a session, so that its chat can follow it.
pub(crate) const CODEX_VARIABLE: &str = "KODOSI_CODEX_SERVER";
const COPILOT_INSTRUCTIONS: &str = "COPILOT_CUSTOM_INSTRUCTIONS_DIRS";
const COPILOT_SKILLS: &str = "COPILOT_SKILLS_DIRS";
/// The features that Copilot CLI turns on for one run. Its word `--experimental` would turn on more
/// than extensions, and would stay in the person's settings.
const COPILOT_FEATURES: &str = "COPILOT_CLI_ENABLED_FEATURE_FLAGS";
const CLAUDE_PLUGINS: &str = "CLAUDE_CODE_PLUGIN_DIRS";
pub(super) const OPENCODE_CONFIG: &str = "OPENCODE_CONFIG_CONTENT";
const PLUGIN: &str = "plugin";
const CURSOR_PLUGIN: &str = "cursor";
const COPILOT_PLUGIN: &str = "copilot";
pub(super) const ANTIGRAVITY_PLUGIN: &str = "antigravity";
const COPILOT_EXTENSION: &str = "plugin:kodosi:kodosi";
const NOTE: &str = "kodosi.md";

#[derive(Debug, Clone, Default)]
pub(crate) struct Notes {
    pub(crate) shell: PathBuf,
    pub(crate) folder: PathBuf,
    pub(crate) installed: Installed,
    pub(crate) codex_servers: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Installed {
    pub(crate) cursor_plugins: bool,
    pub(crate) opencode_version: Option<u64>,
}

pub(crate) fn notes_folder(data_root: &Path) -> PathBuf {
    data_root.join("agents")
}

pub(crate) const PLUGIN_NAME: &str = "kodosi";

const CLAUDE_HOOKS: &str = r#"{
  "modules": ["./link.js"],
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "kodosi skill context"
          }
        ]
      }
    ]
  }
}
"#;

#[cfg(unix)]
const ANTIGRAVITY_HOOKS: &str = r#"{
  "kodosi": {
    "SessionStart": [
      {
        "type": "command",
        "command": "if [ -n \"$KODOSI_SESSION_ID\" ]; then kodosi internal-agy-context; else printf '{}'; fi"
      }
    ]
  }
}
"#;

#[cfg(not(unix))]
const ANTIGRAVITY_HOOKS: &str = r#"{
  "kodosi": {
    "SessionStart": [
      {
        "type": "command",
        "command": "if defined KODOSI_SESSION_ID (kodosi internal-agy-context) else (echo {})"
      }
    ]
  }
}
"#;

pub(crate) fn write_notes(folder: &Path) -> io::Result<()> {
    let note = skills::CONTEXT.trim();
    let note_with = |head: &str| format!("---\n{head}\n---\n\n{note}\n");
    let manifest = format!(
        "{{\n  \"name\": \"{PLUGIN_NAME}\",\n  \"version\": \"{}\",\n  \"description\": \"Work with the people and agents in Kodosi, show files, apps, or a remote desktop on the canvas, use the shared browser, and co-edit documents.\"\n}}\n",
        crate::PRODUCT_VERSION
    );
    let own = [
        (
            ".github/instructions/kodosi.instructions.md",
            &note_with("applyTo: \"**\"") as &str,
        ),
        (NOTE, &format!("{note}\n")),
        ("plugin/.claude-plugin/plugin.json", &manifest),
        ("plugin/hooks/hooks.json", CLAUDE_HOOKS),
        (
            "plugin/hooks/chat.mjs",
            include_str!("../../../links/chat.mjs"),
        ),
        (
            "plugin/hooks/claude-rows.mjs",
            include_str!("../../../links/claude-rows.mjs"),
        ),
        (
            "plugin/hooks/link.js",
            include_str!("../../../links/claude.js"),
        ),
        ("cursor/.cursor-plugin/plugin.json", &manifest),
        ("cursor/rules/kodosi.mdc", &note_with("alwaysApply: true")),
        ("copilot/plugin.json", &manifest),
        (
            "copilot/extensions/kodosi/chat.mjs",
            include_str!("../../../links/chat.mjs"),
        ),
        (
            "copilot/extensions/kodosi/copilot-history.mjs",
            include_str!("../../../links/copilot-history.mjs"),
        ),
        (
            "copilot/extensions/kodosi/extension.mjs",
            include_str!("../../../links/copilot.mjs"),
        ),
        ("antigravity/plugin.json", &manifest),
        ("antigravity/hooks.json", ANTIGRAVITY_HOOKS),
    ];
    skills::put(folder, own)?;
    for plugin in [PLUGIN, CURSOR_PLUGIN, ANTIGRAVITY_PLUGIN] {
        skills::put(&folder.join(plugin).join("skills"), skills::FILES)?;
    }
    Ok(())
}

/// The variables with which the agents of a session find the note, the manuals and the chat, after
/// what the person named.
pub(crate) fn variables(notes: &Path) -> Vec<(&'static str, String)> {
    let plugin = plugin(notes, PLUGIN, ".claude-plugin/plugin.json");
    let skills = plugin
        .as_deref()
        .map(|plugin| Path::new(plugin).join("skills"));
    let skills = skills.as_deref().and_then(Path::to_str);
    let separator = if cfg!(windows) { ";" } else { ":" };
    let own = [
        (COPILOT_INSTRUCTIONS, ",", notes.to_str()),
        (COPILOT_SKILLS, ",", skills),
        (COPILOT_FEATURES, ",", Some("EXTENSIONS")),
        (CLAUDE_PLUGINS, separator, plugin.as_deref()),
    ];
    let own = own.into_iter().filter_map(|(variable, separator, own)| {
        let mut named = std::env::var(variable).unwrap_or_default();
        if !named.is_empty() {
            named.push_str(separator);
        }
        named.push_str(own?);
        Some((variable, named))
    });
    own.collect()
}

/// The folder of a plugin that `write_notes` made.
fn plugin(notes: &Path, name: &str, manifest: &str) -> Option<String> {
    let plugin = notes.join(name);
    let made = plugin.join(manifest).is_file();
    plugin.to_str().filter(|_| made).map(str::to_owned)
}

pub(super) fn copilot_words(notes: &Path) -> Vec<String> {
    let plugin = plugin(notes, COPILOT_PLUGIN, "plugin.json");
    plugin.map_or_default(|plugin| vec!["--plugin-dir".to_owned(), plugin])
}

pub(super) fn cursor_plugin(notes: &Path) -> Option<String> {
    plugin(notes, CURSOR_PLUGIN, ".cursor-plugin/plugin.json")
}

pub(super) fn opencode_config(notes: &Path) -> Option<String> {
    let note = notes.join(NOTE);
    let note = note.to_str().filter(|_| note.is_file())?;
    Some(json!({ "instructions": [note] }).to_string())
}

/// Lets Copilot CLI load Kodosi's extension in this folder's repository without a question.
pub(super) fn allow_copilot_link(home: &Path, folder: &Path) -> io::Result<()> {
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
        "extensionName": COPILOT_EXTENSION,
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
pub(super) fn copilot_chat_note(home: &Path) -> Option<Text> {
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
    disabled.contains(&json!(COPILOT_EXTENSION)).then(|| {
        text!(
            "Copilot CLI turned off Kodosi's extension, so it has no chat. Turn it on in /extensions, then start it again."
        )
    })
}

impl Launcher {
    /// Puts the note, the manuals and the plugins beside the agents.
    pub(crate) fn settle_in(&self) {
        if let Err(error) = write_notes(&self.notes) {
            tracing::warn!(%error, "the note for agents was not written");
        }
        if let Err(error) = self.mount_plugin(false) {
            tracing::warn!(%error, "Kodosi's plugin for Antigravity CLI was not linked");
        }
    }

    /// Takes back what Kodosi changed in the agents' own folders.
    pub(crate) async fn clear_up(&self) {
        self.quiet.release_all().await;
        if let Err(error) = self.unmount_plugin() {
            tracing::warn!(%error, "Kodosi's plugin for Antigravity CLI was not removed");
        }
    }

    /// Puts into the agent's own folders what it needs before the line starts it in this folder.
    pub(crate) async fn prepare(self: &Arc<Self>, launch: &Launch, folder: Option<PathBuf>) {
        let Some((agent, account)) = launch.agent.clone() else {
            return;
        };
        let launcher = Arc::clone(self);
        let preparing = move || launcher.prepare_here(agent, account.as_deref(), folder.as_deref());
        drop(tokio::task::spawn_blocking(preparing).await);
    }

    pub(super) fn prepare_here(&self, agent: Agent, account: Option<&Path>, folder: Option<&Path>) {
        if let Err(error) = (agent.known().prepare)(self, account, folder) {
            let agent = agent.label();
            tracing::warn!(%error, agent, "an agent starts without all that Kodosi has for it");
        }
    }
}

/// The settings of an agent, when they are a file of a usual size.
pub(super) fn read_json(file: &Path) -> Option<Value> {
    const MOST_BYTES: usize = 1024 * 1024;
    let is_file = fs::metadata(file).ok()?.is_file();
    let read = is_file.then(|| crate::saver::read_json(file, MOST_BYTES));
    read?.ok()
}
