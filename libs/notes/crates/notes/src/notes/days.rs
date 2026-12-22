use std::{collections::BTreeMap, io};

use super::{Notes, search::summarize};
use crate::{
    body::task,
    book::Unit,
    contract::{DayEntry, LeafState, ToView},
    date,
};

impl Notes {
    pub(super) fn week(&self, monday: &str) -> (Vec<LeafState>, Vec<String>) {
        let mut leaves = Vec::new();
        let mut deferred = Vec::new();
        if let Some(replica) = self.units.get(&format!("week:{monday}"))
            && let Unit::Week { days } = &replica.local
        {
            for day in days.keys() {
                let leaf = format!("day:{day}");
                if let Some(state) = self.opening_leaf(leaf.clone()) {
                    leaves.push(state);
                } else {
                    deferred.push(leaf);
                }
            }
            if let Some((_, Unit::Week { days: incoming })) = &replica.waiting {
                deferred.extend(
                    incoming
                        .keys()
                        .filter(|day| !days.contains_key(*day))
                        .map(|day| format!("day:{day}")),
                );
            }
        }
        (leaves, deferred)
    }

    pub(super) fn days(&self) -> Vec<DayEntry> {
        let mut entries = Vec::new();
        for replica in self.units.values() {
            let Unit::Week { days } = &replica.local else {
                continue;
            };
            for (day, body) in days {
                if !body.is_blank() {
                    entries.push(DayEntry {
                        day: day.clone(),
                        summary: summarize(body),
                    });
                }
            }
        }
        entries.sort_by(|a, b| b.day.cmp(&a.day));
        entries
    }

    pub(super) fn add(&mut self, day: &str, text: &str, out: &mut Vec<ToView>) -> io::Result<()> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = text.trim();
        if !date::is_day(day) || text.is_empty() {
            return Ok(());
        }
        let leaf = format!("day:{day}");
        let mut body = self.current_body(&leaf)?;
        body.text = if body.text.trim().is_empty() {
            text.to_owned()
        } else {
            format!("{}\n{text}", body.text.trim_end())
        };
        body.tidy();
        if self.put(&leaf, body.clone())? {
            let rev = self.rev(&leaf);
            out.push(ToView::Leaf { leaf, rev, body });
        }
        Ok(())
    }

    pub(super) fn carry(&mut self, today: &str, out: &mut Vec<ToView>) -> io::Result<()> {
        let leaf = format!("day:{today}");
        let body = self.stored_body(&leaf);
        let mut lines = body.lines();
        if lines.is_empty() {
            lines.push("");
        }
        let originals = lines.len();
        let mut kept = BTreeMap::new();
        let mut added = BTreeMap::<Option<usize>, Vec<usize>>::new();
        let mut cleared = Vec::new();
        let earlier = self
            .units
            .values()
            .filter_map(|replica| match &replica.local {
                Unit::Week { days } => Some(days),
                _ => None,
            })
            .flatten()
            .filter(|(day, _)| day.as_str() < today)
            .map(|(day, page)| (day.as_str(), page));
        for (day, page) in std::iter::once((today, &body)).chain(earlier) {
            let mut path = Vec::<(usize, &str)>::new();
            let mut rest = Vec::new();
            let mut moved = false;
            for (index, (line, task)) in page.task_lines().enumerate() {
                let Some(task) = task else {
                    path.clear();
                    rest.push(line);
                    continue;
                };
                let depth = task.indent.len() + task.indent.matches('\t').count();
                while path.last().is_some_and(|(level, _)| *level >= depth) {
                    path.pop();
                }
                let parent = kept.get(&path).copied();
                path.push((depth, task.words));
                if day == today {
                    kept.insert(path.clone(), index);
                } else if task.done {
                    rest.push(line);
                } else {
                    moved = true;
                    kept.entry(path.clone()).or_insert_with(|| {
                        let at = lines.len();
                        lines.push(line);
                        added.entry(parent).or_default().push(at);
                        at
                    });
                }
            }
            if moved {
                cleared.push((format!("day:{day}"), rest.join("\n")));
            }
        }
        if !added.is_empty() {
            let mut order = (0..originals).map(Some).collect::<Vec<_>>();
            let first = lines[0].trim();
            let title = !first.starts_with("```")
                && !(first.starts_with('|') && first.ends_with('|'))
                && task(first).is_none();
            order.insert(usize::from(title), None);
            order.reverse();
            let mut merged = Vec::new();
            while let Some(row) = order.pop() {
                if let Some(at) = row {
                    merged.push(lines[at]);
                }
                if let Some(children) = added.remove(&row) {
                    order.extend(children.into_iter().rev().map(Some));
                }
            }
            let mut body = self.current_body(&leaf)?;
            body.replace_text(merged.join("\n"));
            if !self.put(&leaf, body.clone())? {
                return Ok(());
            }
            out.push(ToView::Leaf {
                leaf: leaf.clone(),
                rev: self.rev(&leaf),
                body,
            });
        }
        for (leaf, text) in cleared {
            let mut body = self.current_body(&leaf)?;
            body.replace_text(text);
            if self.put(&leaf, body.clone())? {
                out.push(ToView::Leaf {
                    leaf: leaf.clone(),
                    rev: self.rev(&leaf),
                    body,
                });
            }
        }
        Ok(())
    }
}
