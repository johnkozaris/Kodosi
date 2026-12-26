//! The rules for words that a person has not sent yet. The runtime keeps the words and an app shows
//! them in a text field, so both go by these.

use serde::{Deserialize, Serialize};
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory as _};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatDraft {
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub literal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
}

/// What happens to unsent words, besides typing.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum DraftAction {
    /// Words come from elsewhere, such as dictation or a question about a picture.
    Append { text: String },
    /// Words come from elsewhere and stand on a line of their own, such as a question to Dosi about
    /// something on the canvas.
    Line { text: String },
    /// These were here first, so what the person wrote since then comes after them.
    Join { kept: ChatDraft },
    /// This arrived. What the person wrote since then stays.
    Sent { draft: ChatDraft },
    /// This did not arrive. It stands above what the person wrote since then.
    Returned { draft: ChatDraft },
}

impl From<&str> for ChatDraft {
    fn from(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            ..Self::default()
        }
    }
}

impl ChatDraft {
    #[must_use]
    pub fn step(self, action: DraftAction) -> Self {
        match action {
            DraftAction::Append { text } => self.append(&text),
            DraftAction::Line { text } => self.line(&text),
            DraftAction::Join { kept } => self.join(kept),
            DraftAction::Sent { draft } => self.without(&draft),
            DraftAction::Returned { draft } => self.below(draft),
        }
    }

    pub(crate) fn append(self, words: &str) -> Self {
        Self::put(joined(&self.text, words), self.quote)
    }

    fn line(self, words: &str) -> Self {
        let written = self.text.trim();
        let text = if written.is_empty() {
            words.to_owned()
        } else {
            format!("{written}\n{words}")
        };
        Self::put(text, self.quote)
    }

    /// A slash that nobody typed as the first letter begins a message, not a command.
    fn put(text: String, quote: Option<String>) -> Self {
        let literal = text.trim_start().starts_with('/');
        Self {
            text,
            literal,
            quote,
        }
    }

    fn join(self, kept: Self) -> Self {
        let quote = self.quote.clone().or_else(|| kept.quote.clone());
        let words = if self.text.is_empty() {
            kept
        } else if kept.text.is_empty() {
            self
        } else {
            kept.append(&self.text)
        };
        Self { quote, ..words }
    }

    pub(crate) fn without(self, sent: &Self) -> Self {
        let quote = self
            .quote
            .filter(|quote| Some(quote) != sent.quote.as_ref());
        let words = sent.text.trim();
        let rest = self.text.trim_start().strip_prefix(words);
        match rest.filter(|_| !words.is_empty()) {
            Some(rest) => Self::put(rest.trim_start().to_owned(), quote),
            None => Self { quote, ..self },
        }
    }

    pub(crate) fn below(self, returned: Self) -> Self {
        if self.text.trim().is_empty() {
            return returned;
        }
        let text = format!("{}\n{}", returned.text.trim_end(), self.text);
        Self::put(text, self.quote.or(returned.quote))
    }

    /// The words as they go out, with what they answer to above them.
    pub(crate) fn message(&self) -> String {
        let quote = self.quote.as_deref().map(quoted).unwrap_or_default();
        match (quote.is_empty(), self.text.trim()) {
            (true, words) => words.to_owned(),
            (false, "") => quote,
            (false, words) => format!("{quote}\n\n{words}"),
        }
    }
}

fn quoted(words: &str) -> String {
    let lines = words.trim().lines().map(|line| format!("> {line}"));
    lines.collect::<Vec<_>>().join("\n")
}

/// Two pieces of text as one, with a space between them where their writing has one.
#[must_use]
pub fn joined(before: &str, after: &str) -> String {
    let (last, first) = (before.chars().next_back(), after.chars().next());
    let apart = last.zip(first).is_some_and(|(last, first)| {
        !(last.is_whitespace()
            || first.is_whitespace()
            || closes_phrase(first)
            || writes_without_spaces(last)
            || writes_without_spaces(first))
    });
    let space = if apart { " " } else { "" };
    format!("{before}{space}{after}")
}

fn closes_phrase(letter: char) -> bool {
    match letter.general_category() {
        GeneralCategory::ConnectorPunctuation
        | GeneralCategory::DashPunctuation
        | GeneralCategory::ClosePunctuation
        | GeneralCategory::FinalPunctuation => true,
        GeneralCategory::OtherPunctuation => !matches!(letter, '¿' | '¡'),
        _ => false,
    }
}

const fn writes_without_spaces(letter: char) -> bool {
    matches!(letter,
        '\u{3000}'..='\u{30FF}'
        | '\u{31F0}'..='\u{31FF}'
        | '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{9FFF}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FF00}'..='\u{FFEF}'
        | '\u{20000}'..='\u{2FA1F}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(text: &str) -> ChatDraft {
        ChatDraft {
            text: text.to_owned(),
            ..ChatDraft::default()
        }
    }

    #[test]
    fn what_a_person_wrote_while_a_message_went_out_stays_and_nothing_else() {
        let after = |now: &str, sent: &str| draft(now).without(&draft(sent)).text;
        assert_eq!(after("  Look at this \n", "Look at this"), "");
        assert_eq!(after("Look at this and that", "Look at this"), "and that");
        assert_eq!(after("One\n\nTwo", "One"), "Two");
        assert_eq!(after("Something else", "Look at this"), "Something else");
        assert_eq!(after("Only a picture went", ""), "Only a picture went");
        assert_eq!(draft("Two").below(draft("One\n")).text, "One\nTwo");
        assert_eq!(draft("").below(draft("One")).text, "One");
        let rest = draft("Try /clear").without(&draft("Try"));
        assert!(rest.literal, "a slash that was in the middle is no command");
    }

    #[test]
    fn words_that_were_begun_early_join_the_unsent_ones_of_their_conversation() {
        let kept = ChatDraft {
            quote: Some("What now?".to_owned()),
            ..draft("これは")
        };
        let both = draft("テスト").join(kept.clone());
        assert_eq!(
            (both.text.as_str(), both.quote.as_deref()),
            ("これはテスト", Some("What now?"))
        );
        assert_eq!(draft("").join(kept.clone()), kept);
        assert_eq!(draft("Hello").append("there").text, "Hello there");
        assert_eq!(
            draft(" Hello \n").line("What is this?").text,
            "Hello\nWhat is this?"
        );
        assert_eq!(draft(" ").line("What is this?").text, "What is this?");
        assert_eq!(draft("Hello").append(", you").text, "Hello, you");
        assert_eq!(kept.message(), "> What now?\n\nこれは");
    }
}
