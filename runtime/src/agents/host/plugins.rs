use std::path::Path;

use super::quiet;

pub(crate) const CONTEXT: &str = include_str!("../../../skills/kodosi/CONTEXT.md");
pub(crate) const CONTEXT_VARIABLE: &str = "KODOSI_AGENT_CONTEXT";
pub(crate) const COPILOT_INSTRUCTIONS: &str = "COPILOT_CUSTOM_INSTRUCTIONS_DIRS";
pub(crate) const COPILOT_SKILLS: &str = "COPILOT_SKILLS_DIRS";
pub(crate) const CLAUDE_PLUGINS: &str = "CLAUDE_CODE_PLUGIN_DIRS";
pub(super) const OPENCODE_CONFIG: &str = "OPENCODE_CONFIG_CONTENT";
pub(crate) const SKILL: &str = include_str!("../../../skills/kodosi/SKILL.md");
pub(crate) const CANVAS_SKILL: &str = include_str!("../../../skills/kodosi-canvas/SKILL.md");
pub(crate) const DESKTOP_SKILL: &str = include_str!("../../../skills/kodosi-desktop/SKILL.md");
pub(crate) const DOCUMENTS_SKILL: &str = include_str!("../../../skills/kodosi-documents/SKILL.md");
pub(crate) const MEETING_SKILL: &str = include_str!("../../../skills/kodosi-call-notes/SKILL.md");
pub(crate) const DRAWING_SKILL: &str = include_str!("../../../skills/kodosi-drawing/SKILL.md");
pub(crate) const PENCIL: &str = include_str!("../../../../libs/notes/views/kit/src/pencil.ts");
pub(crate) const PAGE: &str = include_str!("../../../skills/kodosi-canvas/assets/page.html");
const PLUGIN: &str = "plugin";
const CURSOR_PLUGIN: &str = "cursor";
const COPILOT_PLUGIN: &str = "copilot";
const ANTIGRAVITY_PLUGIN: &str = "antigravity";
const COPILOT_EXTENSION: &str = "plugin:kodosi:kodosi";
const NOTE: &str = "kodosi.md";

#[derive(Debug, Clone, Default)]
pub(crate) struct Notes {
    pub(crate) shell: std::path::PathBuf,
    pub(crate) folder: std::path::PathBuf,
    pub(crate) installed: Installed,
    pub(crate) codex_servers: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Installed {
    pub(crate) cursor_plugins: bool,
    pub(crate) opencode_version: Option<u64>,
}

pub(crate) fn notes_folder(data_root: &Path) -> std::path::PathBuf {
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

pub(crate) fn write_notes(folder: &Path) -> std::io::Result<()> {
    let plugin = folder.join(PLUGIN);
    let extension = folder
        .join(COPILOT_PLUGIN)
        .join("extensions")
        .join("kodosi");
    let manifest = format!(
        "{{\n  \"name\": \"{PLUGIN_NAME}\",\n  \"version\": \"{}\",\n  \"description\": \"Work with the people and agents in Kodosi, show files, apps, or a remote desktop on the canvas, use the shared browser, and co-edit documents.\"\n}}\n",
        crate::PRODUCT_VERSION
    );
    let cursor = folder.join(CURSOR_PLUGIN);
    let antigravity = folder.join(ANTIGRAVITY_PLUGIN);
    let skills = |plugin: &Path| {
        let skills = plugin.join("skills");
        [
            (skills.join("kodosi").join("SKILL.md"), SKILL.to_owned()),
            (
                skills.join("kodosi-desktop").join("SKILL.md"),
                DESKTOP_SKILL.to_owned(),
            ),
            (
                skills.join("kodosi-canvas").join("SKILL.md"),
                CANVAS_SKILL.to_owned(),
            ),
            (
                skills
                    .join("kodosi-canvas")
                    .join("assets")
                    .join("page.html"),
                PAGE.to_owned(),
            ),
            (
                skills.join("kodosi-documents").join("SKILL.md"),
                DOCUMENTS_SKILL.to_owned(),
            ),
            (
                skills.join("kodosi-call-notes").join("SKILL.md"),
                MEETING_SKILL.to_owned(),
            ),
            (
                skills.join("kodosi-drawing").join("SKILL.md"),
                DRAWING_SKILL.to_owned(),
            ),
            (
                skills
                    .join("kodosi-drawing")
                    .join("assets")
                    .join("pencil.ts"),
                PENCIL.to_owned(),
            ),
        ]
    };
    let files = [
        (
            folder
                .join(".github")
                .join("instructions")
                .join("kodosi.instructions.md"),
            format!("---\napplyTo: \"**\"\n---\n\n{}\n", CONTEXT.trim()),
        ),
        (folder.join(NOTE), format!("{}\n", CONTEXT.trim())),
        (
            plugin.join(".claude-plugin").join("plugin.json"),
            manifest.clone(),
        ),
        (
            plugin.join("hooks").join("hooks.json"),
            CLAUDE_HOOKS.to_owned(),
        ),
        (
            plugin.join("hooks").join("chat.mjs"),
            crate::chat::CHAT_MODULE.to_owned(),
        ),
        (
            plugin.join("hooks").join("link.js"),
            crate::chat::CLAUDE_MODULE.to_owned(),
        ),
        (
            cursor.join(".cursor-plugin").join("plugin.json"),
            manifest.clone(),
        ),
        (
            folder.join(COPILOT_PLUGIN).join("plugin.json"),
            manifest.clone(),
        ),
        (
            extension.join("chat.mjs"),
            crate::chat::CHAT_MODULE.to_owned(),
        ),
        (
            extension.join("copilot-history.mjs"),
            crate::chat::COPILOT_HISTORY.to_owned(),
        ),
        (
            extension.join("extension.mjs"),
            crate::chat::COPILOT_EXTENSION.to_owned(),
        ),
        (
            cursor.join("rules").join("kodosi.mdc"),
            format!("---\nalwaysApply: true\n---\n\n{}\n", CONTEXT.trim()),
        ),
        (antigravity.join("plugin.json"), manifest),
        (antigravity.join("hooks.json"), ANTIGRAVITY_HOOKS.to_owned()),
    ]
    .into_iter()
    .chain(skills(&plugin))
    .chain(skills(&cursor))
    .chain(skills(&antigravity));
    for (file, text) in files {
        if std::fs::read_to_string(&file).is_ok_and(|current| current == text) {
            continue;
        }
        if let Some(parent) = file.parent() {
            kodosi_os::fs::create_private_dir(parent)?;
        }
        kodosi_os::fs::write_private(&file, text.as_bytes())?;
    }
    Ok(())
}

pub(crate) fn plugin_dirs(notes: &Path) -> Option<String> {
    let plugin = plugin_dir(notes)?;
    let separator = if cfg!(windows) { ";" } else { ":" };
    Some(
        std::env::var(CLAUDE_PLUGINS)
            .ok()
            .filter(|folders| !folders.is_empty())
            .map_or_else(
                || plugin.clone(),
                |folders| format!("{folders}{separator}{plugin}"),
            ),
    )
}

pub(crate) fn skill_dirs(notes: &Path) -> Option<String> {
    let skills = Path::new(&plugin_dir(notes)?).join("skills");
    let skills = skills.to_str()?.to_owned();
    Some(
        std::env::var(COPILOT_SKILLS)
            .ok()
            .filter(|folders| !folders.is_empty())
            .map_or_else(|| skills.clone(), |folders| format!("{folders},{skills}")),
    )
}

fn plugin_dir(notes: &Path) -> Option<String> {
    let plugin = notes.join(PLUGIN);
    plugin
        .join(".claude-plugin")
        .join("plugin.json")
        .is_file()
        .then(|| plugin.to_str().map(str::to_owned))
        .flatten()
}

pub(crate) fn copilot_arguments(notes: &Path) -> Option<[String; 3]> {
    let plugin = notes.join(COPILOT_PLUGIN);
    if !plugin.join("plugin.json").is_file() {
        return None;
    }
    Some([
        "--plugin-dir".into(),
        plugin.to_str()?.into(),
        "--experimental".into(),
    ])
}

pub(crate) fn allow_copilot_link(home: &Path, folder: &Path) -> std::io::Result<()> {
    const APPROVALS: &str = "permissions-config.json";
    const APPROVALS_LOCK: &str = "permissions-config.json.transaction.lock";
    let invalid = |message: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, message);
    let folder = kodosi_os::fs::canonicalize(folder)?;
    let location = crate::worktree::repository(&folder)
        .unwrap_or(&folder)
        .to_str()
        .ok_or_else(|| invalid("the folder's name is not UTF-8"))?
        .to_owned();
    std::fs::create_dir_all(home)?;
    let file = home.join(APPROVALS);
    let _lock = quiet::lock_beside(&file, APPROVALS_LOCK)?;
    let mut approvals =
        quiet::read::<serde_json::Value>(&file)?.unwrap_or_else(|| serde_json::json!({}));
    let approval = serde_json::json!({
        "kind": "extension-permission-access",
        "extensionName": COPILOT_EXTENSION,
    });
    let listed = approvals
        .as_object_mut()
        .ok_or_else(|| invalid("Copilot's approvals are not an object"))?
        .entry("locations")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| invalid("Copilot's locations are not an object"))?
        .entry(location)
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| invalid("a location of Copilot is not an object"))?
        .entry("tool_approvals")
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
        .ok_or_else(|| invalid("Copilot's tool approvals are not a list"))?;
    if listed.contains(&approval) {
        return Ok(());
    }
    listed.push(approval);
    let mut text = serde_json::to_vec_pretty(&approvals)?;
    text.push(b'\n');
    kodosi_os::fs::replace_keeping_permissions(&file, &text)
}

pub(super) fn read_json(file: &Path) -> Option<serde_json::Value> {
    use std::io::Read as _;
    const MOST_BYTES: u64 = 1024 * 1024;
    if !std::fs::metadata(file).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .ok()?
        .take(MOST_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MOST_BYTES {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

pub(crate) enum OwnTitle {
    Command(String),
    Off,
}

pub(crate) fn antigravity_title_command(home: &Path) -> Option<OwnTitle> {
    let settings = home
        .join(".gemini")
        .join("antigravity-cli")
        .join("settings.json");
    let title = read_json(&settings)?.get("title")?.clone();
    if title.get("enabled").and_then(serde_json::Value::as_bool) == Some(false) {
        return Some(OwnTitle::Off);
    }
    let command = title.get("command")?.as_str()?.trim();
    (!command.is_empty()).then(|| OwnTitle::Command(command.to_owned()))
}

fn antigravity_plugin_paths(home: &Path, notes: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let source = notes.join(ANTIGRAVITY_PLUGIN);
    let source = kodosi_os::fs::canonicalize(&source).unwrap_or(source);
    let target = home
        .join(".gemini")
        .join("config")
        .join("plugins")
        .join(PLUGIN_NAME);
    (source, target)
}

#[cfg(not(unix))]
const ANTIGRAVITY_MARKER: &str = ".kodosi-managed";

#[cfg(not(unix))]
fn managed_antigravity_dir(target: &Path, source: &Path) -> bool {
    std::fs::read_to_string(target.join(ANTIGRAVITY_MARKER))
        .is_ok_and(|owner| owner.trim() == source.to_string_lossy().as_ref())
}

#[cfg(not(unix))]
fn sync_tree(source: &Path, target: &Path, keep_marker: bool) -> std::io::Result<()> {
    for entry in std::fs::read_dir(target)? {
        let entry = entry?;
        let name = entry.file_name();
        if keep_marker && name == ANTIGRAVITY_MARKER {
            continue;
        }
        if !source.join(&name).exists() {
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                std::fs::remove_dir_all(path)?;
            } else {
                std::fs::remove_file(path)?;
            }
        }
    }
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&to)?;
            sync_tree(&from, &to, false)?;
        } else {
            let bytes = std::fs::read(&from)?;
            if std::fs::read(&to).ok().as_deref() != Some(bytes.as_slice()) {
                kodosi_os::fs::write_private(&to, &bytes)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn mount_antigravity_plugin(
    home: &Path,
    notes: &Path,
    create_root: bool,
) -> std::io::Result<()> {
    let source = notes.join(ANTIGRAVITY_PLUGIN);
    if !source.join("plugin.json").is_file() {
        return Ok(());
    }
    let gemini = home.join(".gemini");
    if !create_root && !gemini.is_dir() {
        return Ok(());
    }
    let (source, target) = antigravity_plugin_paths(home, notes);
    #[cfg(unix)]
    {
        match std::fs::symlink_metadata(&target) {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                match std::os::unix::fs::symlink(&source, &target) {
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
                    result => result,
                }
            }
            Err(error) => Err(error),
        }
    }
    #[cfg(not(unix))]
    {
        match std::fs::symlink_metadata(&target) {
            Ok(metadata)
                if metadata.file_type().is_dir() && managed_antigravity_dir(&target, &source) =>
            {
                sync_tree(&source, &target, true)
            }
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                match std::fs::create_dir(&target) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                }
                let result = kodosi_os::fs::write_private(
                    &target.join(ANTIGRAVITY_MARKER),
                    source.to_string_lossy().as_bytes(),
                )
                .and_then(|()| sync_tree(&source, &target, true));
                if result.is_err() {
                    drop(std::fs::remove_dir_all(&target));
                }
                result
            }
            Err(error) => Err(error),
        }
    }
}

pub(crate) fn unmount_antigravity_plugin(home: &Path, notes: &Path) -> std::io::Result<()> {
    let (source, target) = antigravity_plugin_paths(home, notes);
    #[cfg(unix)]
    {
        match std::fs::symlink_metadata(&target) {
            Ok(metadata)
                if metadata.file_type().is_symlink()
                    && std::fs::read_link(&target).ok().as_deref() == Some(source.as_path()) =>
            {
                std::fs::remove_file(&target)
            }
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
    #[cfg(not(unix))]
    {
        match std::fs::symlink_metadata(&target) {
            Ok(metadata)
                if metadata.file_type().is_dir() && managed_antigravity_dir(&target, &source) =>
            {
                std::fs::remove_dir_all(&target)
            }
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
}

pub(crate) fn copilot_chat_note(home: &Path) -> Option<crate::text::Text> {
    let value = read_json(&home.join("settings.json"))?;
    let extensions = value.get("extensions")?.as_object()?;
    let disabled_all = extensions
        .get("enabled")
        .and_then(serde_json::Value::as_bool)
        .map_or_else(
            || {
                matches!(
                    extensions.get("mode").and_then(serde_json::Value::as_str),
                    Some("disabled" | "load_only")
                )
            },
            |enabled| !enabled,
        );
    if disabled_all {
        return Some(crate::text!(
            "Copilot CLI has extensions turned off, so it has no chat. Run copilot config extensions.enabled true, then start it again."
        ));
    }
    let disabled_kodosi = extensions
        .get("disabledExtensions")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|list| {
            list.iter()
                .any(|item| item.as_str() == Some(COPILOT_EXTENSION))
        });
    disabled_kodosi.then(|| {
        crate::text!(
            "Copilot CLI turned off Kodosi's extension, so it has no chat. Turn it on in /extensions, then start it again."
        )
    })
}

pub(super) fn cursor_plugin(notes: &Path) -> Option<String> {
    let plugin = notes.join(CURSOR_PLUGIN);
    if !plugin.join(".cursor-plugin").join("plugin.json").is_file() {
        return None;
    }
    plugin.to_str().map(str::to_owned)
}

pub(super) fn opencode_config(notes: &Path) -> Option<String> {
    let note = notes.join(NOTE);
    if !note.is_file() {
        return None;
    }
    Some(serde_json::json!({ "instructions": [note.to_str()?] }).to_string())
}
