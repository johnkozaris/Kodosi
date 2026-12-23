//! The folder where Dosi's agent works, and what it learns there when it starts.

use std::{
    io::{BufRead as _, BufReader, Read as _},
    path::{Path, PathBuf},
};

use crate::dosi::{DosiFile, PerFile, conversation::clip};

const READY_SKILLS: &[(&str, &str)] = &[
    ("kodosi", crate::agents::SKILL),
    ("kodosi-canvas", crate::agents::CANVAS_SKILL),
    ("kodosi-desktop", crate::agents::DESKTOP_SKILL),
    ("kodosi-documents", crate::agents::DOCUMENTS_SKILL),
    ("kodosi-drawing", crate::agents::DRAWING_SKILL),
    ("kodosi-dosi", SKILL),
    ("kodosi-call-notes", crate::agents::MEETING_SKILL),
    (
        "kodosi-end-of-day",
        include_str!("../../../skills/kodosi-dosi/skills/kodosi-end-of-day/SKILL.md"),
    ),
    (
        "kodosi-hand-off",
        include_str!("../../../skills/kodosi-dosi/skills/kodosi-hand-off/SKILL.md"),
    ),
    (
        "kodosi-morning-brief",
        include_str!("../../../skills/kodosi-dosi/skills/kodosi-morning-brief/SKILL.md"),
    ),
    (
        "kodosi-review-session",
        include_str!("../../../skills/kodosi-dosi/skills/kodosi-review-session/SKILL.md"),
    ),
    (
        "kodosi-tidy-up",
        include_str!("../../../skills/kodosi-dosi/skills/kodosi-tidy-up/SKILL.md"),
    ),
];
const MAX_SKILLS: usize = 60;
const MAX_HEADER_BYTES: u64 = 64 * 1024;
const MAX_DESCRIPTION_BYTES: usize = 240;
const MAX_INLINE_SECTION_BYTES: usize = 8 * 1024;
const MAX_SYSTEM_PROMPT_BYTES: usize = 24 * 1024;

const BUILTIN: &str = include_str!("../../../skills/kodosi-dosi/BUILTIN.md");
pub(in crate::dosi) const DEFAULT_SOUL: &str = include_str!("../../../skills/kodosi-dosi/SOUL.md");
pub(in crate::dosi) const DEFAULT_MEMORY: &str = "# Memory\n";
const DEFAULT_AGENTS: &str = include_str!("../../../skills/kodosi-dosi/AGENTS.md");
pub(crate) const SKILL: &str = include_str!("../../../skills/kodosi-dosi/SKILL.md");

impl DosiFile {
    pub(in crate::dosi) const fn name(self) -> &'static str {
        match self {
            Self::Instructions => "SOUL.md",
            Self::Memory => "MEMORY.md",
        }
    }

    /// The words that Dosi comes with.
    pub(in crate::dosi) const fn original(self) -> &'static str {
        match self {
            Self::Instructions => DEFAULT_SOUL,
            Self::Memory => DEFAULT_MEMORY,
        }
    }
}

pub(in crate::dosi) fn path(home: &Path) -> PathBuf {
    home.join(".kodosi").join("dosi")
}

pub(in crate::dosi) fn has_memory_content(text: &str) -> bool {
    let trimmed = text.trim();
    let rest = trimmed
        .strip_prefix("# Memory")
        .or_else(|| trimmed.strip_prefix("# memory"))
        .map_or(trimmed, str::trim);
    !rest.is_empty()
}

fn inline_section(text: &str, file: DosiFile) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= MAX_INLINE_SECTION_BYTES {
        return trimmed.to_owned();
    }
    format!(
        "{}\n\n(Truncated for length; read `{}` in your workspace for the full text.)",
        &trimmed[..trimmed.floor_char_boundary(MAX_INLINE_SECTION_BYTES)],
        file.name()
    )
}

fn description(path: &Path) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct FrontMatter {
        description: String,
    }
    let file = std::fs::File::open(path).ok()?;
    let mut reader = BufReader::with_capacity(1024, file).take(MAX_HEADER_BYTES + 1);
    let mut header = String::new();
    reader.read_line(&mut header).ok()?;
    let first = header.trim_end_matches(['\r', '\n']);
    if !matches!(first, "---" | "\u{feff}---") {
        return None;
    }
    header.clear();
    loop {
        let start = header.len();
        if reader.read_line(&mut header).ok()? == 0 || reader.limit() == 0 {
            return None;
        }
        if header[start..].trim_end_matches(['\r', '\n']) == "---" {
            header.truncate(start);
            break;
        }
    }
    let matter: FrontMatter = serde_yaml::from_str(&header).ok()?;
    let mut words = String::with_capacity(matter.description.len().min(MAX_DESCRIPTION_BYTES));
    for word in matter.description.split_whitespace() {
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(word);
        if words.len() > MAX_DESCRIPTION_BYTES {
            return Some(clip(&words, MAX_DESCRIPTION_BYTES));
        }
    }
    (!words.is_empty()).then_some(words)
}

pub(in crate::dosi) fn skills(folder: &Path) -> String {
    let mut paths = std::fs::read_dir(folder.join("skills"))
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            Some(format!("skills/{name}/SKILL.md"))
        })
        .collect::<Vec<_>>();
    paths.sort_unstable();
    let skills = paths
        .into_iter()
        .filter_map(|path| {
            let description = description(&folder.join(&path))?;
            Some(format!("- `{path}`: {description}"))
        })
        .take(MAX_SKILLS)
        .collect::<Vec<_>>();
    if skills.is_empty() {
        return String::new();
    }
    format!(
        "## Your skills\n\nEach skill is a guide for a recurring kind of work. When one fits, read its file first; what the user says now wins over a skill.\n\n{}",
        skills.join("\n")
    )
}

pub(in crate::dosi) fn system_prompt(soul: &str, memory: &str, skills: &str) -> String {
    let mut parts = Vec::new();
    let soul = inline_section(soul, DosiFile::Instructions);
    if !soul.is_empty() {
        parts.push(soul);
    }
    parts.push(BUILTIN.trim().to_owned());
    if has_memory_content(memory) {
        let memory = inline_section(memory, DosiFile::Memory);
        parts.push(format!("## Memory (MEMORY.md)\n\n{memory}"));
    }
    let used: usize = parts.iter().map(String::len).sum::<usize>() + parts.len().saturating_mul(2);
    let room = MAX_SYSTEM_PROMPT_BYTES.saturating_sub(used);
    if !skills.is_empty() && room > 0 {
        if skills.len() <= room {
            parts.push(skills.to_owned());
        } else {
            let note = "\n\n(More skills are listed in `skills/` inside your workspace.)";
            let keep = room.saturating_sub(note.len());
            if keep > 0 {
                let cut = skills[..skills.floor_char_boundary(keep)]
                    .rfind('\n')
                    .unwrap_or_else(|| skills.floor_char_boundary(keep));
                parts.push(format!("{}{note}", &skills[..cut]));
            }
        }
    }
    parts.join("\n\n")
}

pub(in crate::dosi) fn prepare(
    folder: &Path,
    texts: &PerFile<Option<String>>,
) -> std::io::Result<()> {
    if let Some(parent) = folder.parent() {
        kodosi_os::fs::create_private_dir(parent)?;
    }
    kodosi_os::fs::create_private_dir(folder)?;
    for place in ["notes", "skills", "tools"] {
        kodosi_os::fs::create_private_dir(&folder.join(place))?;
    }
    for &(name, skill) in READY_SKILLS {
        let place = folder.join("skills").join(name);
        kodosi_os::fs::create_private_dir(&place)?;
        write_if_changed(&place.join("SKILL.md"), skill)?;
    }
    for (skill, name, body) in [
        ("kodosi-canvas", "page.html", crate::agents::PAGE),
        ("kodosi-drawing", "pencil.ts", crate::agents::PENCIL),
    ] {
        let assets = folder.join("skills").join(skill).join("assets");
        kodosi_os::fs::create_private_dir(&assets)?;
        write_if_changed(&assets.join(name), body)?;
    }

    for (name, initial) in [
        ("watching.md", ""),
        ("AGENTS.md", DEFAULT_AGENTS),
        ("CLAUDE.md", "@AGENTS.md\n"),
    ] {
        let path = folder.join(name);
        if !path.try_exists()?
            && let Err(error) = kodosi_os::fs::write_private_new(&path, initial.as_bytes())
            && error.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(error);
        }
    }
    for file in DosiFile::ALL {
        if let Some(text) = &texts[file] {
            write_if_changed(&folder.join(file.name()), text)?;
        }
    }
    Ok(())
}

fn write_if_changed(path: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|current| current == text) {
        return Ok(());
    }
    kodosi_os::fs::write_private(path, text.as_bytes())
}
