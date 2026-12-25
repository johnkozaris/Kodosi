//! What an edit changes, from the words before and after it.

use crate::chat::{
    host::{MOST_TARGET, cut::start_of},
    steps::{ChangeLine, ChangeSign, FileChange, ToolDetail},
};

const MOST_PAIRS: usize = 250_000;
const MOST_LINES: usize = 160;
const CONTEXT: usize = 3;
const MOST_LINE: usize = 400;
pub(super) const MOST_FILES: usize = 64;
const MOST_MULTI_LINES: usize = 640;

#[derive(Default)]
pub(super) struct Change {
    pub(super) added: u32,
    pub(super) removed: u32,
    pub(super) lines: Vec<ChangeLine>,
}

fn around_edit<'a>(old: &'a str, new: &'a str) -> (&'a str, &'a str) {
    let head = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let start = old.as_bytes()[..head]
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, b)| **b == b'\n')
        .nth(CONTEXT)
        .map_or(0, |(i, _)| i + 1);
    let (old, new) = (&old[start..], &new[start..]);
    let tail = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let trim = old.as_bytes()[old.len() - tail..]
        .iter()
        .enumerate()
        .filter(|(_, b)| **b == b'\n')
        .nth(CONTEXT)
        .map_or(0, |(i, _)| tail - i - 1);
    (&old[..old.len() - trim], &new[..new.len() - trim])
}

fn line_count(text: &str) -> usize {
    text.as_bytes().iter().filter(|&&b| b == b'\n').count()
        + usize::from(!text.is_empty() && !text.ends_with('\n'))
}

pub(super) fn between(old: &str, new: &str) -> Change {
    let mut change = Change::default();
    let (old, new) = around_edit(old, new);
    let removed = line_count(old);
    let added = line_count(new);
    if removed == 0 || added == 0 || removed.saturating_mul(added) > MOST_PAIRS {
        let show_removed = MOST_LINES - added.min(MOST_LINES / 2);
        for line in old.lines().take(show_removed) {
            change.push(ChangeSign::Removed, line);
        }
        for line in new.lines().take(MOST_LINES - change.lines.len()) {
            change.push(ChangeSign::Added, line);
        }
        change.removed = u32::try_from(removed).unwrap_or(u32::MAX);
        change.added = u32::try_from(added).unwrap_or(u32::MAX);
        return change;
    }
    let before = old.lines().collect::<Vec<_>>();
    let after = new.lines().collect::<Vec<_>>();
    let width = after.len() + 1;
    let mut common = vec![0_u32; (before.len() + 1) * width];
    for row in (0..before.len()).rev() {
        for column in (0..after.len()).rev() {
            common[row * width + column] = if before[row] == after[column] {
                common[(row + 1) * width + column + 1] + 1
            } else {
                common[(row + 1) * width + column].max(common[row * width + column + 1])
            };
        }
    }
    let (mut row, mut column) = (0, 0);
    while row < before.len() || column < after.len() {
        if row < before.len() && column < after.len() && before[row] == after[column] {
            change.push(ChangeSign::Same, before[row]);
            row += 1;
            column += 1;
        } else if column == after.len()
            || (row < before.len()
                && common[(row + 1) * width + column] >= common[row * width + column + 1])
        {
            change.push(ChangeSign::Removed, before[row]);
            row += 1;
        } else {
            change.push(ChangeSign::Added, after[column]);
            column += 1;
        }
    }
    change
}

pub(super) fn written(text: &str) -> Change {
    between("", text)
}

pub(super) fn hunks(diff: &str) -> Change {
    let mut change = Change::default();
    for line in diff.lines() {
        change.hunk_line(line);
    }
    change
}

/// What a unified diff changes. It can be of several files. `path` is the name of the only one.
pub(super) fn unified(given: &str, path: &str) -> Option<ToolDetail> {
    let mut files = Vec::new();
    let mut current_path = None;
    let mut current = Change::default();
    let mut in_hunk = false;
    for line in given.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if !current.lines.is_empty() {
                files.push(std::mem::take(&mut current).file(current_path.unwrap_or(path)));
                if files.len() == MOST_FILES {
                    break;
                }
            }
            in_hunk = false;
            current_path = rest
                .split_once(" b")
                .map(|(_, b)| b)
                .filter(|b| b.starts_with('/'));
        } else if line.starts_with("@@") {
            in_hunk = true;
        } else if in_hunk {
            current.hunk_line(line);
        } else if let Some(file) = line.strip_prefix("+++ b")
            && file.starts_with('/')
        {
            current_path = Some(file);
        } else if let Some(file) = line.strip_prefix("+++ ")
            && file != "/dev/null"
        {
            current_path = Some(file);
        } else if let Some(file) = line.strip_prefix("--- a")
            && file.starts_with('/')
            && current_path.is_none()
        {
            current_path = Some(file);
        }
    }
    if !current.lines.is_empty() {
        files.push(current.file(current_path.unwrap_or(path)));
    }
    if files.len() == 1 && !path.is_empty() {
        files[0].path = start_of(path, MOST_TARGET).to_owned();
    }
    detail_many(files)
}

impl Change {
    fn hunk_line(&mut self, line: &str) {
        let sign = match line.as_bytes().first() {
            Some(b'+') => ChangeSign::Added,
            Some(b'-') => ChangeSign::Removed,
            Some(b' ') => ChangeSign::Same,
            _ => return,
        };
        self.push(sign, &line[1..]);
    }

    fn push(&mut self, sign: ChangeSign, line: &str) {
        match sign {
            ChangeSign::Added => self.added = self.added.saturating_add(1),
            ChangeSign::Removed => self.removed = self.removed.saturating_add(1),
            ChangeSign::Same => {}
        }
        if self.lines.len() < MOST_LINES {
            self.lines.push(ChangeLine {
                sign,
                text: line.chars().take(MOST_LINE).collect(),
            });
        }
    }

    pub(super) fn detail(self, path: String) -> ToolDetail {
        ToolDetail::Change {
            files: vec![self.into_file(path)],
        }
    }

    pub(super) fn file(self, path: &str) -> FileChange {
        self.into_file(start_of(path, MOST_TARGET).to_owned())
    }

    fn into_file(self, path: String) -> FileChange {
        FileChange {
            path,
            display: None,
            added: self.added,
            removed: self.removed,
            lines: self.lines,
        }
    }

    pub(super) fn then(mut self, next: Self) -> Self {
        self.added = self.added.saturating_add(next.added);
        self.removed = self.removed.saturating_add(next.removed);
        let room = MOST_LINES.saturating_sub(self.lines.len());
        self.lines.extend(next.lines.into_iter().take(room));
        self
    }
}

pub(super) fn detail_many(mut files: Vec<FileChange>) -> Option<ToolDetail> {
    let count = files.len();
    if count == 0 {
        return None;
    }
    let mut budget = MOST_MULTI_LINES;
    for (index, file) in files.iter_mut().enumerate() {
        file.lines.truncate(budget / (count - index));
        budget -= file.lines.len();
    }
    Some(ToolDetail::Change { files })
}
