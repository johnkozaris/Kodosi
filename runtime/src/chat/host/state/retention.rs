use std::collections::HashSet;

use super::super::{ChatNote, MOST_DIALOGUE, MOST_STEPS};
use super::{Chat, ChatBody, ChatChange, ChatItem, ToolDetail, ToolKind, ToolState};

// Step previews are optional detail. Never spend the conversation budget on them.
const RECENT_STEPS: usize = 40;
const HISTORY_BYTES_PER_GROUP: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Retention {
    Step,
    Preview,
    Highlight,
}

impl ChatBody {
    fn step_priority(&self) -> Option<Retention> {
        Some(match self {
            Self::Reasoning { live: false, .. } => Retention::Step,
            Self::Reasoning { .. } | Self::CanvasFile { .. } => Retention::Highlight,
            Self::Tool { tool } => match &tool.detail {
                Some(ToolDetail::Plan { .. }) => return None,
                Some(ToolDetail::Agent { children, .. })
                    if children.iter().any(|child| child.state != ToolState::Done) =>
                {
                    Retention::Highlight
                }
                _ if tool.state != ToolState::Done || tool.kind == ToolKind::Question => {
                    Retention::Highlight
                }
                _ if !tool.pictures.is_empty() => Retention::Preview,
                _ => Retention::Step,
            },
            _ => return None,
        })
    }

    fn preview_bytes(&self) -> usize {
        match self {
            Self::Person { text, .. }
            | Self::Text { text, .. }
            | Self::Reasoning { text, .. }
            | Self::Pictures { text, .. }
            | Self::Note {
                note: ChatNote::Recap { text } | ChatNote::Failed { text, .. },
            } => text.len(),
            Self::Sources { sources } => sources.iter().map(|s| s.label.len() + s.url.len()).sum(),
            Self::Tool { tool } => match &tool.detail {
                Some(ToolDetail::Command {
                    command, output, ..
                }) => command.len() + output.len(),
                Some(ToolDetail::Plan { text } | ToolDetail::Output { text }) => text.len(),
                Some(ToolDetail::Mcp {
                    input,
                    output,
                    error,
                    ..
                }) => input.len() + output.len() + error.len(),
                Some(ToolDetail::Change { files }) => files
                    .iter()
                    .map(|file| {
                        file.path.len()
                            + file.lines.iter().map(|line| line.text.len()).sum::<usize>()
                    })
                    .sum(),
                Some(ToolDetail::Agent { said, children, .. }) => {
                    said.len() + children.iter().map(|child| child.text.len()).sum::<usize>()
                }
                Some(ToolDetail::Question { questions, answers }) => {
                    let choices = questions.iter().map(|q| {
                        q.question.len()
                            + q.options
                                .iter()
                                .map(|option| option.label.len() + option.description.len())
                                .sum::<usize>()
                    });
                    choices.chain(answers.iter().map(String::len)).sum()
                }
                None => 0,
            },
            _ => 0,
        }
    }

    // A completed tool can keep its identity, target, outcome and changed paths
    // without holding the full output. Never rewrite a running command.
    fn release_preview(&mut self) -> usize {
        let Self::Tool { tool } = self else { return 0 };
        if tool.state != ToolState::Done {
            return 0;
        }
        match &mut tool.detail {
            Some(ToolDetail::Command { output, .. } | ToolDetail::Output { text: output }) => {
                std::mem::take(output).len()
            }
            Some(ToolDetail::Change { files }) => files
                .iter_mut()
                .map(|file| {
                    std::mem::take(&mut file.lines)
                        .into_iter()
                        .map(|line| line.text.len())
                        .sum::<usize>()
                })
                .sum(),
            Some(ToolDetail::Mcp { input, output, .. }) => {
                std::mem::take(input).len() + std::mem::take(output).len()
            }
            _ => 0,
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Budget {
    steps: usize,
    step_bytes: usize,
    dialogue: usize,
    dialogue_bytes: usize,
}

fn groups(items: &[ChatItem]) -> impl Iterator<Item = &[ChatItem]> {
    items.chunk_by(|_, item| matches!(item.body, ChatBody::Sources { .. }))
}

impl Budget {
    fn measure(items: &[ChatItem]) -> Self {
        let mut budget = Self::default();
        for group in groups(items) {
            budget.include(
                &group[0].body,
                group.iter().map(|item| item.body.preview_bytes()).sum(),
            );
        }
        budget
    }

    fn include(&mut self, body: &ChatBody, bytes: usize) {
        if body.step_priority().is_some() {
            self.steps += 1;
            self.step_bytes += bytes;
        } else {
            self.dialogue += 1;
            self.dialogue_bytes += bytes;
        }
    }

    pub(super) fn appended(&mut self, body: &ChatBody) {
        self.include(body, body.preview_bytes());
    }

    pub(super) fn resized(&mut self, step: bool, old: usize, new: usize) {
        let total = if step {
            &mut self.step_bytes
        } else {
            &mut self.dialogue_bytes
        };
        *total = *total - old + new;
    }

    fn over_dialogue(&self) -> bool {
        self.dialogue > MOST_DIALOGUE || self.dialogue_bytes > HISTORY_BYTES_PER_GROUP
    }

    fn over_steps(&self) -> bool {
        self.steps > MOST_STEPS || self.step_bytes > HISTORY_BYTES_PER_GROUP
    }
}

impl Chat {
    pub(super) fn trim(&mut self) {
        let mut usage = *self
            .budget
            .get_or_insert_with(|| Budget::measure(&self.items));
        if !usage.over_dialogue() && !usage.over_steps() {
            return;
        }

        // Dialogue eviction removes a whole prefix, including any associated steps.
        // References always travel with their parent.
        let mut removed = Vec::new();
        let mut candidates = Vec::new();
        let mut index = 0;
        for group in groups(&self.items) {
            let end = index + group.len();
            let step = group[0].body.step_priority();
            let bytes = group
                .iter()
                .map(|item| item.body.preview_bytes())
                .sum::<usize>();
            if usage.over_dialogue() {
                self.dialogue_full = true;
                removed.extend(index..end);
                if step.is_some() {
                    usage.steps -= 1;
                    usage.step_bytes -= bytes;
                } else {
                    usage.dialogue -= 1;
                    usage.dialogue_bytes -= bytes;
                }
            } else if let Some(priority) = step {
                let recent = candidates.len() >= usage.steps.saturating_sub(RECENT_STEPS);
                candidates.push((recent, priority, index, end, bytes));
            }
            index = end;
        }
        // A count limit needs whole rows. A byte limit should first discard
        // optional payloads, and never a read which would free no bytes.
        candidates.sort_unstable_by_key(|&(recent, rank, index, ..)| (recent, rank, index));
        for (_, _, index, end, bytes) in candidates.drain(..usage.steps.saturating_sub(MOST_STEPS))
        {
            removed.extend(index..end);
            usage.step_bytes -= bytes;
            usage.steps -= 1;
        }
        let mut compacted = Vec::new();
        for (_, _, index, _, bytes) in &mut candidates {
            if !usage.over_steps() {
                break;
            }
            let freed = self.items[*index].body.release_preview();
            if freed > 0 {
                usage.step_bytes -= freed;
                *bytes -= freed;
                compacted.push(*index);
            }
        }
        for (_, _, index, end, bytes) in candidates {
            if !usage.over_steps() {
                break;
            }
            if bytes > 0 {
                removed.extend(index..end);
                usage.step_bytes -= bytes;
                usage.steps -= 1;
            }
        }
        removed.sort_unstable();
        for index in compacted {
            if removed.binary_search(&index).is_err() {
                self.publish(self.items[index].clone());
            }
        }
        self.remove_rows(removed);
        self.budget = Some(usage);
    }

    pub(super) fn remove_rows(&mut self, removed: Vec<usize>) {
        if removed.is_empty() {
            return;
        }
        self.budget = None;
        for (start, _) in &mut self.gaps {
            *start -= removed.partition_point(|index| *index < *start);
        }
        let mut index = 0;
        let mut next = removed.into_iter().peekable();
        let mut ids = Vec::new();
        self.items.retain(|item| {
            let discard = next.next_if_eq(&index).is_some();
            index += 1;
            if discard {
                self.activity_dirty |= item.body.affects_activity();
                ids.push(item.id.clone());
            }
            !discard
        });
        let gone: HashSet<_> = ids.iter().collect();
        let history = self
            .changes
            .iter()
            .any(|change| matches!(change, ChatChange::Insert { .. }));
        self.changes.retain(|change| match change {
            ChatChange::Item { item } => history || !gone.contains(&item.id),
            ChatChange::Text { id, .. } | ChatChange::ToolText { id, .. } => !gone.contains(id),
            _ => true,
        });
        self.changes
            .extend(ids.into_iter().map(|id| ChatChange::Remove { id }));
    }
}
