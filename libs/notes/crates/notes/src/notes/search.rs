use super::Notes;
use crate::{
    body::{Body, SPACE, attachment, drawing},
    book::Unit,
    contract::LeafSummary,
};

impl Notes {
    pub(super) fn search(&self, query: &str) -> Vec<String> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        let says = |text: &str| text.to_lowercase().contains(&needle);
        let holds =
            |body: &Body| says(&body.text) || body.files.values().any(|file| says(&file.name));
        let pages = self.list().pages.iter().filter_map(|page| {
            let leaf = format!("page:{}", page.id);
            let written = match self.units.get(&leaf).map(|unit| &unit.local) {
                Some(Unit::Page { body }) => holds(body),
                _ => false,
            };
            (written || says(&page.name)).then_some(leaf)
        });
        let days = self
            .calendar()
            .filter(|(day, body)| day.contains(&needle) || holds(body))
            .map(|(day, _)| format!("day:{day}"));
        pages.chain(days).collect()
    }
}

fn without_mark(line: &str) -> &str {
    let line = line.trim();
    ["### ", "## ", "# ", "- ", "* ", "> "]
        .iter()
        .find_map(|mark| line.strip_prefix(mark))
        .unwrap_or(line)
        .trim()
}

/// What a list says of a page: its first two lines that have words.
pub(super) fn summarize(body: &Body) -> LeafSummary {
    let mut said = Vec::new();
    let mut open_tasks = 0;
    for (line, task) in body.task_lines() {
        if task.as_ref().is_some_and(|task| !task.done) {
            open_tasks += 1;
        }
        let block = line == SPACE || drawing(line).is_some() || attachment(line).is_some();
        if said.len() == 2 || block {
            continue;
        }
        let words = task.map_or_else(|| without_mark(line), |task| task.words.trim());
        if !words.is_empty() && words != "---" && !words.starts_with("```") {
            said.push(words);
        }
    }
    let line = |at: usize, limit| {
        said.get(at)
            .map_or_else(String::new, |words| words.chars().take(limit).collect())
    };
    LeafSummary {
        title: line(0, 120),
        preview: line(1, 160),
        open_tasks,
        has_ink: !body.ink.is_empty(),
        has_files: !body.files.is_empty(),
    }
}
