//! What agents say, as parts of the chat.

use serde_json::Value;

use super::super::{
    MOST_OPTIONS, MOST_TARGET, MOST_TEXT,
    cut::start_of,
    json::{list, text},
    mcp::visible_content,
    private::web_source,
    state::Chat,
};
use crate::{
    chat::{
        items::{ChatBody, ChatNote, ChatSource},
        questions::{ChatOption, ChatPick, ChatQuestion},
        steps::{ChatTask, TaskState},
    },
    text::Text,
};

const MOST_TASKS: usize = 64;
const MOST_SOURCES: usize = 16;
const MOST_ENTRIES: usize = 64;

pub(super) fn answer(words: &str, live: bool) -> ChatBody {
    ChatBody::Text {
        text: start_of(words, MOST_TEXT).to_owned(),
        live,
    }
}

pub(super) fn reasoning(words: &str, live: bool) -> ChatBody {
    ChatBody::Reasoning {
        text: start_of(words, MOST_TEXT).to_owned(),
        live,
    }
}

/// The words of an agent, which are the same in every language.
pub(super) fn own_words(words: &str) -> Text {
    Text::verbatim(start_of(words, MOST_TARGET))
}

pub(super) fn failed_note(error: Text, text: &str) -> ChatBody {
    let text = start_of(text, MOST_TARGET).to_owned();
    ChatNote::Failed { error, text }.into()
}

pub(super) fn question(question: &Value, multiple: bool) -> ChatQuestion {
    ChatQuestion {
        question: start_of(text(question, "question"), MOST_TARGET * 2).to_owned(),
        header: start_of(text(question, "header"), MOST_TARGET).to_owned(),
        options: list(question, "options")
            .take(MOST_OPTIONS)
            .map(|option| ChatOption {
                label: own_words(text(option, "label")),
                description: start_of(text(option, "description"), MOST_TARGET * 2).to_owned(),
            })
            .collect(),
        multiple,
        optional: false,
    }
}

/// What the agent hears for the options of its question at these places, or for the words of the person.
pub(super) fn heard(question: &Value, given: &[ChatPick]) -> Option<Vec<String>> {
    let options = list(question, "options").collect::<Vec<_>>();
    let heard = given.iter().map(|pick| match pick {
        ChatPick::Option(place) => {
            let option = options.get(usize::try_from(*place).ok()?)?;
            Some(text(option, "label").to_owned())
        }
        ChatPick::Words(words) => Some(words.clone()),
    });
    heard.collect()
}

/// The steps of a plan.
pub(super) fn tasks<'a>(steps: impl Iterator<Item = &'a Value>, key: &str) -> Vec<ChatTask> {
    let steps = steps.take(MOST_TASKS).map(|step| ChatTask {
        text: start_of(text(step, key), MOST_TARGET).to_owned(),
        state: match text(step, "status") {
            "completed" | "done" => TaskState::Done,
            "inProgress" | "in_progress" => TaskState::Working,
            _ => TaskState::Pending,
        },
    });
    steps.collect()
}

pub(super) fn sources<'a>(entries: impl Iterator<Item = &'a Value>) -> Vec<ChatSource> {
    let mut sources = Vec::new();
    for entry in entries
        .take(MOST_ENTRIES)
        .filter(|entry| visible_content(entry))
    {
        let address = text(entry, "url");
        let Some(url) = web_source(address) else {
            continue;
        };
        if sources
            .iter()
            .any(|known: &ChatSource| known.url == address)
        {
            continue;
        }
        let title = text(entry, "title").trim();
        let label = if title.is_empty() || title.chars().any(crate::text::is_hidden) {
            url.host_str().unwrap_or_default()
        } else {
            title
        };
        sources.push(ChatSource {
            label: start_of(label, MOST_TARGET).to_owned(),
            url: address.to_owned(),
        });
        if sources.len() == MOST_SOURCES {
            break;
        }
    }
    sources
}

pub(super) fn writing(chat: &Chat) -> bool {
    let mut items = chat.this_turn();
    items.any(|item| matches!(item.body, ChatBody::Text { live: true, .. }))
}
