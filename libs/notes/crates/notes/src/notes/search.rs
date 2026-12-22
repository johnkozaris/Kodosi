use super::Notes;
use crate::{
    body::Body,
    book::Unit,
    contract::{LeafSummary, ToView},
};

impl Notes {
    pub(super) fn search(&self, view: String, query: &str, out: &mut Vec<ToView>) {
        let needle = query.trim().to_lowercase();
        let mut leaves = Vec::new();
        if !needle.is_empty() {
            for page in self.pages() {
                let leaf = format!("page:{}", page.id);
                let body = self.stored_body(&leaf);
                if page.name.to_lowercase().contains(&needle)
                    || body.text.to_lowercase().contains(&needle)
                    || body
                        .files
                        .values()
                        .any(|file| file.name.to_lowercase().contains(&needle))
                {
                    leaves.push(leaf);
                }
            }
            for replica in self.units.values() {
                let Unit::Week { days } = &replica.local else {
                    continue;
                };
                for (day, body) in days {
                    if day.contains(&needle)
                        || body.text.to_lowercase().contains(&needle)
                        || body
                            .files
                            .values()
                            .any(|file| file.name.to_lowercase().contains(&needle))
                    {
                        leaves.push(format!("day:{day}"));
                    }
                }
            }
        }
        out.push(ToView::SearchResult {
            to: view,
            query: query.to_owned(),
            leaves,
        });
    }
}

fn strip_markdown_prefix(line: &str) -> &str {
    let mut s = line.trim();
    if let Some(rest) = s
        .strip_prefix("### ")
        .or_else(|| s.strip_prefix("## "))
        .or_else(|| s.strip_prefix("# "))
    {
        s = rest.trim();
    } else if let Some(rest) = s
        .strip_prefix("- ")
        .or_else(|| s.strip_prefix("* "))
        .or_else(|| s.strip_prefix("> "))
    {
        s = rest.trim();
    }
    s
}

pub(super) fn summarize(body: &Body) -> LeafSummary {
    let mut title = String::new();
    let mut preview = String::new();
    let mut open_tasks = 0u32;
    for (raw, task) in body.task_lines() {
        if task.as_ref().is_some_and(|task| !task.done) {
            open_tasks += 1;
        }
        if !preview.is_empty() {
            continue;
        }
        if crate::body::drawing(raw).is_some() || crate::body::attachment(raw).is_some() {
            continue;
        }
        let clean = task.map_or_else(|| strip_markdown_prefix(raw), |task| task.words.trim());
        if clean.is_empty() || clean == "---" || clean.starts_with("```") {
            continue;
        }
        if title.is_empty() {
            title = clean.chars().take(120).collect();
        } else if preview.is_empty() {
            preview = clean.chars().take(160).collect();
        }
    }
    LeafSummary {
        title,
        preview,
        open_tasks,
        has_ink: !body.ink.is_empty(),
        has_files: !body.files.is_empty(),
    }
}
