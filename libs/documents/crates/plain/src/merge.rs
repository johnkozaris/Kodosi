use text::{
    diff,
    merge::{self, Hunk},
};

use crate::{
    Change, Model,
    lines::{Edit, Text},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    base: Text,
    write: Text,
    hunks: Vec<Hunk>,
}

impl Written {
    pub(crate) fn distance(&self) -> usize {
        self.hunks
            .iter()
            .map(|(old, new)| old.len() + new.len())
            .sum()
    }
}

pub(crate) fn compare(from: &Model, to: &Model) -> Vec<Change> {
    let base = Text::new(&from.doc);
    let write = Text::new(&to.doc);
    let hunks = diff::changed(&base.lines(), &write.lines());
    if hunks.is_empty() {
        return Vec::new();
    }
    vec![Change::Written(Written { base, write, hunks })]
}

pub(crate) fn edits(now: &Text, written: &Written) -> Vec<Edit> {
    let base = written.base.lines();
    let write = written.write.lines();
    let current = now.lines();
    let stretches = merge::stretches(diff::changed(&base, &current), &written.hunks);
    stretches
        .into_iter()
        .filter_map(|stretch| {
            let mut lines: Vec<&str> = Vec::new();
            let mut at = stretch.base.start;
            for (old, new) in &written.hunks[stretch.written] {
                lines.extend(&base[at..old.start]);
                lines.extend(&write[new.clone()]);
                at = old.end;
            }
            lines.extend(&base[at..stretch.base.end]);
            let there = current[stretch.now.clone()] == lines[..]
                || (stretch.now.is_empty() && current[stretch.before] == lines[..]);
            (!there).then(|| now.lines_edit(stretch.now, &lines))?
        })
        .collect()
}
