//! What Dosi's agent writes in the turn that runs on this computer.

use std::{collections::HashMap, time::Instant};

use uuid::Uuid;

use super::{Conversation, MAX_TEXT_BYTES, append_clipped, blank_reply, clip, now};
use crate::dosi::{
    DosiAttachment, DosiBody, DosiItem, DosiToolStatus, DosiVoice, expression::Cues, live,
    receipt::Shown,
};

const MAX_OUTPUT_BYTES: usize = 4 * 1024;

struct Block {
    item: String,
    clipped: bool,
    began: Option<Instant>,
    cues: Cues,
}

#[derive(Default)]
pub(super) struct Running {
    turn: Option<String>,
    voice: Option<DosiVoice>,
    blocks: HashMap<String, Block>,
    tools: HashMap<String, String>,
}

impl Conversation {
    pub(in crate::dosi) fn turn(&self) -> Option<&str> {
        self.running.turn.as_deref()
    }

    pub(in crate::dosi) fn begin(
        &mut self,
        turn: String,
        person: Option<(&str, Vec<DosiAttachment>)>,
        voice: Option<DosiVoice>,
    ) -> Option<DosiItem> {
        self.running = Running {
            turn: Some(turn),
            voice,
            ..Running::default()
        };
        person.map(|(text, attachments)| {
            self.push(DosiBody::Person {
                text: text.to_owned(),
                attachments,
            })
        })
    }

    pub(in crate::dosi) fn end(&mut self) {
        self.running.turn = None;
    }

    pub(in crate::dosi) fn push(&mut self, body: DosiBody) -> DosiItem {
        let item = DosiItem {
            id: Uuid::now_v7().to_string(),
            turn: self
                .running
                .turn
                .clone()
                .unwrap_or_else(|| Uuid::now_v7().to_string()),
            at: now(),
            computer: None,
            body,
        };
        self.place(item.clone());
        item
    }

    fn block(
        &mut self,
        block: &str,
        body: impl FnOnce() -> DosiBody,
    ) -> Option<(&mut DosiItem, &mut Block)> {
        let known = self.running.blocks.get(block).and_then(|known| {
            self.entries
                .iter()
                .rposition(|entry| entry.item.id == known.item)
        });
        let position = known.unwrap_or_else(|| {
            let item = self.push(body()).id;
            self.running.blocks.insert(
                block.to_owned(),
                Block {
                    item,
                    clipped: false,
                    began: None,
                    cues: Cues::default(),
                },
            );
            self.entries.len() - 1
        });
        Some((
            &mut self.entries.get_mut(position)?.item,
            self.running.blocks.get_mut(block)?,
        ))
    }

    pub(in crate::dosi) fn stream(
        &mut self,
        block: &str,
        more: String,
        reasoning: bool,
    ) -> Option<String> {
        if more.is_empty() {
            return None;
        }
        let soniox = self.running.voice == Some(DosiVoice::Soniox);
        let (item, writing) = self.block(block, || {
            if reasoning {
                DosiBody::Reasoning {
                    text: String::new(),
                    live: true,
                    seconds: None,
                }
            } else {
                DosiBody::Text {
                    text: String::new(),
                    live: true,
                    emotion: None,
                }
            }
        })?;
        if writing.clipped {
            return None;
        }
        if soniox
            && let DosiBody::Text {
                text,
                emotion,
                live: true,
            } = &mut item.body
        {
            writing.clipped = writing.cues.append(text, emotion, more, true);
            return (!text.trim().is_empty()).then(|| item.id.clone());
        }
        let current = live::growing_mut(&mut item.body)?;
        if reasoning {
            writing.began.get_or_insert_with(Instant::now);
        }
        writing.clipped = append_clipped(current, &more, MAX_TEXT_BYTES);
        Some(item.id.clone())
    }

    pub(in crate::dosi) fn text_done(&mut self, block: &str, more: String) -> Option<DosiItem> {
        if more.trim().is_empty() && !self.running.blocks.contains_key(block) {
            return None;
        }
        let mut emotion = None;
        let text = if more.is_empty() {
            let existing = self
                .running
                .blocks
                .get(block)
                .and_then(|writing| self.entries.iter().rfind(|e| e.item.id == writing.item))
                .and_then(|entry| match &entry.item.body {
                    DosiBody::Text {
                        text, emotion: e, ..
                    } => Some((text.clone(), *e)),
                    _ => None,
                });
            let Some((mut text, mut existing_emotion)) = existing else {
                return None;
            };
            if self.running.voice == Some(DosiVoice::Soniox)
                && let Some(writing) = self.running.blocks.get_mut(block)
                && writing.cues.pending()
            {
                writing
                    .cues
                    .append(&mut text, &mut existing_emotion, String::new(), false);
            }
            emotion = existing_emotion;
            text
        } else if self.running.voice == Some(DosiVoice::Soniox) {
            let mut text = String::new();
            Cues::default().append(&mut text, &mut emotion, more, false);
            text
        } else {
            clip(&more, MAX_TEXT_BYTES)
        };
        if text.trim().is_empty() {
            if let Some(writing) = self.running.blocks.remove(block) {
                self.entries.retain(|entry| entry.item.id != writing.item);
            }
            return None;
        }
        let (item, _) = self.block(block, || DosiBody::Text {
            text: String::new(),
            live: false,
            emotion: None,
        })?;
        item.body = DosiBody::Text {
            text,
            live: false,
            emotion,
        };
        Some(item.clone())
    }

    pub(in crate::dosi) fn reasoning_done(&mut self, block: &str, text: &str) -> Option<DosiItem> {
        let (item, writing) = self.block(block, || DosiBody::Reasoning {
            text: String::new(),
            live: false,
            seconds: None,
        })?;
        let seconds = writing
            .began
            .take()
            .map(|start| u32::try_from(start.elapsed().as_secs()).unwrap_or(u32::MAX));
        let text = match &item.body {
            DosiBody::Reasoning { text: streamed, .. } if text.is_empty() => streamed.clone(),
            _ => clip(text, MAX_TEXT_BYTES),
        };
        item.body = DosiBody::Reasoning {
            text,
            live: false,
            seconds,
        };
        Some(item.clone())
    }

    pub(in crate::dosi) fn tool_start(&mut self, id: String, shown: Shown) -> Option<DosiItem> {
        let Shown::Receipt(receipt) = shown else {
            self.running.tools.remove(&id);
            return None;
        };
        let item = self.push(DosiBody::Tool {
            action: receipt.action,
            target: receipt.target,
            text: receipt.text,
            status: DosiToolStatus::Running,
            output: None,
            words: None,
        });
        self.running.tools.insert(id, item.id.clone());
        Some(item)
    }

    pub(in crate::dosi) fn tool_end(
        &mut self,
        id: &str,
        failed: bool,
        output: &str,
    ) -> Option<DosiItem> {
        let item_id = self.running.tools.remove(id)?;
        let item = self.find(&item_id)?;
        if let DosiBody::Tool {
            status,
            output: shown,
            ..
        } = &mut item.body
        {
            *status = if failed {
                DosiToolStatus::Failed
            } else {
                DosiToolStatus::Done
            };
            let output = output.trim();
            *shown = (!output.is_empty()).then(|| clip(output, MAX_OUTPUT_BYTES));
        }
        Some(item.clone())
    }

    pub(in crate::dosi) fn unfinished(&self) -> Option<(&str, Vec<&DosiItem>)> {
        let turn = self.turn()?;
        let mut items = self
            .entries
            .iter()
            .rev()
            .filter(|entry| entry.mine && entry.item.turn == turn)
            .map(|entry| &entry.item)
            .filter(|item| live::unfinished(&item.body) && !blank_reply(item))
            .take(live::MAX_LIVE_ITEMS)
            .collect::<Vec<_>>();
        items.reverse();
        Some((turn, items))
    }

    pub(in crate::dosi) fn settle(&mut self, interrupted: bool) -> Vec<DosiItem> {
        let Some(turn) = self.running.turn.clone() else {
            return Vec::new();
        };
        if self.running.voice == Some(DosiVoice::Soniox) {
            // An interrupted provider need not send TextDone. Release any literal partial prefix.
            for block in self
                .running
                .blocks
                .values_mut()
                .filter(|block| block.cues.pending())
            {
                if let Some(entry) = self
                    .entries
                    .iter_mut()
                    .rfind(|entry| entry.item.id == block.item)
                    && let DosiBody::Text {
                        text,
                        emotion,
                        live: true,
                    } = &mut entry.item.body
                {
                    block.cues.append(text, emotion, String::new(), false);
                }
            }
        }
        self.entries
            .retain(|entry| !entry.mine || entry.item.turn != turn || !blank_reply(&entry.item));
        let mut changed = Vec::new();
        for entry in self
            .entries
            .iter_mut()
            .filter(|entry| entry.mine && entry.item.turn == turn)
        {
            let body = finished(entry.item.body.clone(), interrupted);
            if body != entry.item.body {
                entry.item.body = body;
                changed.push(entry.item.clone());
            }
        }
        changed
    }

    pub(in crate::dosi) fn close_questions(&mut self, only_mine: bool) -> Vec<DosiItem> {
        let mut changed = Vec::new();
        for entry in &mut self.entries {
            if (entry.mine || !only_mine)
                && let DosiBody::Question { answer, .. } = &mut entry.item.body
                && answer.is_none()
            {
                *answer = Some(Vec::new());
                changed.push(entry.item.clone());
            }
        }
        changed
    }
}

fn finished(mut body: DosiBody, interrupted: bool) -> DosiBody {
    match &mut body {
        DosiBody::Text { live, .. } | DosiBody::Reasoning { live, .. } => *live = false,
        DosiBody::Tool { status, .. } if *status == DosiToolStatus::Running => {
            *status = if interrupted {
                DosiToolStatus::Failed
            } else {
                DosiToolStatus::Done
            };
        }
        _ => {}
    }
    body
}
