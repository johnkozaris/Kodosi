use std::{collections::BTreeMap, io};

use super::{Notes, search::summarize};
use crate::{
    body::{Body, task},
    book::Unit,
    contract::{DayEntry, ToView},
    date,
};

impl Notes {
    /// Everything that is written in the calendar, by day.
    pub(super) fn calendar(&self) -> impl Iterator<Item = (&String, &Body)> {
        let weeks = self.units.values().filter_map(|unit| match &unit.local {
            Unit::Week { days } => Some(days),
            _ => None,
        });
        weeks.flatten().filter(|(_, body)| !body.is_blank())
    }

    pub(super) fn days(&self) -> Vec<DayEntry> {
        let mut entries: Vec<_> = self
            .calendar()
            .map(|(day, body)| DayEntry {
                day: day.clone(),
                summary: summarize(body),
            })
            .collect();
        entries.sort_by(|a, b| b.day.cmp(&a.day));
        entries
    }

    /// Tells the views when the list of days says something else of this page now.
    pub(super) fn tell_days(&self, leaf: &str, was: &Body, now: &Body, out: &mut Vec<ToView>) {
        let same = || was.is_blank() == now.is_blank() && summarize(was) == summarize(now);
        if leaf.starts_with("day:") && !same() {
            out.push(ToView::Days { days: self.days() });
        }
    }

    /// Puts words from outside the notebook at the end of a day.
    pub(super) fn add(&mut self, day: &str, text: &str, out: &mut Vec<ToView>) -> io::Result<()> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = text.trim();
        if !date::is_day(day) || text.is_empty() {
            return Ok(());
        }
        let leaf = format!("day:{day}");
        let written = self.body(&leaf)?.text;
        let text = match written.trim_end() {
            "" => text.to_owned(),
            before => format!("{before}\n{text}"),
        };
        self.rewrite(leaf, text, out)?;
        Ok(())
    }

    /// Gives a day other lines. Its handwriting stays beside the lines that it was written at.
    fn rewrite(&mut self, leaf: String, text: String, out: &mut Vec<ToView>) -> io::Result<bool> {
        let mut body = self.body(&leaf)?;
        body.replace_text(text);
        let fits = self.put(&leaf, body, None)?;
        if fits {
            out.push(ToView::Leaf(self.state(leaf)?));
        }
        Ok(fits)
    }

    /// Moves the open tasks of earlier days to today, each below the task that it belongs to.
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
            .calendar()
            .map(|(day, page)| (day.as_str(), page))
            .filter(|(day, _)| *day < today);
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
            if !self.rewrite(leaf, merged.join("\n"), out)? {
                return Ok(());
            }
        }
        for (leaf, text) in cleared {
            self.rewrite(leaf, text, out)?;
        }
        Ok(())
    }
}
