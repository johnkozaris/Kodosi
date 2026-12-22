//! What the agent writes in a turn, as items of the conversation.

use std::{collections::HashMap, time::Instant};

use crate::dosi::{
    DosiBody, DosiItem, DosiToolStatus, DosiVoice,
    conversation::{Conversation, MAX_TEXT_BYTES, append_clipped, clip},
    expression::Cues,
    live,
    receipt::Shown,
};
use crate::speech::Emotion;

const MAX_OUTPUT_BYTES: usize = 4 * 1024;

/// The pieces that the agent still writes, by the names that it gives them.
pub(in crate::dosi) struct Writing {
    turn: String,
    voice: Option<DosiVoice>,
    blocks: HashMap<String, Block>,
    tools: HashMap<String, String>,
}

struct Block {
    item: String,
    clipped: bool,
    began: Option<Instant>,
    /// Words for this voice can hold cues, which nobody reads.
    cues: Option<Cues>,
}

impl Block {
    fn append(&mut self, text: &mut String, emotion: &mut Option<Emotion>, more: &str, live: bool) {
        self.clipped = match &mut self.cues {
            Some(cues) => cues.append(text, emotion, more, live),
            None => append_clipped(text, more, MAX_TEXT_BYTES),
        };
    }
}

impl Writing {
    pub(in crate::dosi) fn new(turn: String, voice: Option<DosiVoice>) -> Self {
        Self {
            turn,
            voice,
            blocks: HashMap::new(),
            tools: HashMap::new(),
        }
    }

    pub(in crate::dosi) fn turn(&self) -> &str {
        &self.turn
    }

    pub(in crate::dosi) fn push(&self, chat: &mut Conversation, body: DosiBody) -> DosiItem {
        chat.push(self.turn.clone(), body)
    }

    fn block<'a>(
        &'a mut self,
        chat: &'a mut Conversation,
        name: &str,
        empty: DosiBody,
    ) -> Option<(&'a mut DosiItem, &'a mut Block)> {
        if !self.blocks.contains_key(name) {
            let block = Block {
                item: self.push(chat, empty).id,
                clipped: false,
                began: None,
                cues: (self.voice == Some(DosiVoice::Soniox)).then(Cues::default),
            };
            self.blocks.insert(name.to_owned(), block);
        }
        let block = self.blocks.get_mut(name)?;
        Some((chat.item_mut(&block.item)?, block))
    }

    /// Adds words to a text or a thought. Returns its item, if it shows something.
    pub(in crate::dosi) fn stream(
        &mut self,
        chat: &mut Conversation,
        name: &str,
        more: &str,
        reasoning: bool,
    ) -> Option<String> {
        let empty = if reasoning {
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
        };
        let (item, block) = self.block(chat, name, empty)?;
        if block.clipped {
            return None;
        }
        let text = match &mut item.body {
            DosiBody::Text { text, emotion, .. } => {
                block.append(text, emotion, more, true);
                text
            }
            DosiBody::Reasoning { text, .. } => {
                block.began.get_or_insert_with(Instant::now);
                block.clipped = append_clipped(text, more, MAX_TEXT_BYTES);
                text
            }
            _ => return None,
        };
        (!text.trim().is_empty()).then(|| item.id.clone())
    }

    /// A text is over. `whole` repeats it, or is empty if only its pieces came.
    pub(in crate::dosi) fn text_done(
        &mut self,
        chat: &mut Conversation,
        name: &str,
        whole: &str,
    ) -> Option<DosiItem> {
        let empty = DosiBody::Text {
            text: String::new(),
            live: true,
            emotion: None,
        };
        let (item, block) = self.block(chat, name, empty)?;
        let DosiBody::Text {
            text,
            emotion,
            live,
        } = &mut item.body
        else {
            return None;
        };
        if !whole.is_empty() {
            (*text, *emotion) = (String::new(), None);
            block.cues = block.cues.as_ref().map(|_| Cues::default());
        }
        block.append(text, emotion, whole, false);
        *live = false;
        if !text.trim().is_empty() {
            return Some(item.clone());
        }
        chat.remove(&self.blocks.remove(name)?.item);
        None
    }

    pub(in crate::dosi) fn reasoning_done(
        &mut self,
        chat: &mut Conversation,
        name: &str,
        whole: &str,
    ) -> Option<DosiItem> {
        let empty = DosiBody::Reasoning {
            text: String::new(),
            live: true,
            seconds: None,
        };
        let (item, block) = self.block(chat, name, empty)?;
        if let DosiBody::Reasoning {
            text,
            live,
            seconds,
        } = &mut item.body
        {
            if !whole.is_empty() {
                *text = clip(whole, MAX_TEXT_BYTES);
            }
            *live = false;
            let took = block.began.take().map(|began| began.elapsed().as_secs());
            *seconds = took.map(|took| u32::try_from(took).unwrap_or(u32::MAX));
        }
        Some(item.clone())
    }

    pub(in crate::dosi) fn tool_start(
        &mut self,
        chat: &mut Conversation,
        id: String,
        shown: Shown,
    ) -> Option<DosiItem> {
        let Shown::Receipt(receipt) = shown else {
            self.tools.remove(&id);
            return None;
        };
        let body = DosiBody::Tool {
            action: receipt.action,
            target: receipt.target,
            text: receipt.text,
            status: DosiToolStatus::Running,
            output: None,
            words: None,
        };
        let item = self.push(chat, body);
        self.tools.insert(id, item.id.clone());
        Some(item)
    }

    pub(in crate::dosi) fn tool_end(
        &mut self,
        chat: &mut Conversation,
        id: &str,
        failed: bool,
        told: &str,
    ) -> Option<DosiItem> {
        let item = chat.item_mut(&self.tools.remove(id)?)?;
        if let DosiBody::Tool { status, output, .. } = &mut item.body {
            *status = if failed {
                DosiToolStatus::Failed
            } else {
                DosiToolStatus::Done
            };
            let told = told.trim();
            *output = (!told.is_empty()).then(|| clip(told, MAX_OUTPUT_BYTES));
        }
        Some(item.clone())
    }

    pub(in crate::dosi) fn unfinished<'a>(&self, chat: &'a Conversation) -> Vec<&'a DosiItem> {
        let mut items = chat
            .written_here(&self.turn)
            .rev()
            .filter(|item| live::unfinished(&item.body))
            .take(live::MAX_LIVE_ITEMS)
            .collect::<Vec<_>>();
        items.reverse();
        items
    }

    /// Ends what the agent left open, and returns it.
    pub(in crate::dosi) fn settle(
        mut self,
        chat: &mut Conversation,
        interrupted: bool,
    ) -> Vec<DosiItem> {
        // An agent that stops need not say that a text is over.
        for block in self.blocks.values_mut() {
            if let Some(item) = chat.item_mut(&block.item)
                && let DosiBody::Text {
                    text,
                    emotion,
                    live: true,
                } = &mut item.body
            {
                block.append(text, emotion, "", false);
            }
        }
        chat.settle(&self.turn, interrupted)
    }
}
