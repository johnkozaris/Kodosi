//! A question from a note. The agent reads the words of the note below the question, and a chat folds them away.

use serde::{Deserialize, Serialize};

const FROM: &str = "[Kodosi] From the note \"";
const LANDS: &str =
    "\". Your last message lands on that note, so let it be the answer itself, short and plain.";
const SKETCH: &str = " Make a sketch for Notes and show it on the canvas.";

/// What came along with the words of a person.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
pub struct FromNote {
    pub name: String,
    /// What is written on the note, or on the part of it that the person selected.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
}

impl FromNote {
    /// The question as an agent reads it.
    pub(crate) fn asked(&self, question: &str, sketch: bool) -> String {
        let Self { name, text } = self;
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let wish = if sketch { SKETCH } else { "" };
        let asked = format!("{question}\n\n{FROM}{name}{LANDS}{wish}\n{text}");
        asked.trim().to_owned()
    }

    /// The words of the person, and what came along with them. Everybody can write such a line by hand, so all
    /// that stands below it is in what comes along.
    pub(crate) fn apart(said: &str) -> (&str, Option<Self>) {
        let mut at = 0;
        for line in said.split_inclusive('\n') {
            let below = at + line.len();
            if let Some(name) = name_in(line.trim_end()) {
                let note = Self {
                    name: name.to_owned(),
                    text: said[below..].trim().to_owned(),
                };
                return (said[..at].trim_end(), Some(note));
            }
            at = below;
        }
        (said, None)
    }

    /// Where there is only text: what the person asked, and the note below it.
    pub(crate) fn plain(&self, question: &str) -> String {
        let Self { name, text } = self;
        let plain = format!("{question}\n(from the note \"{name}\")\n{text}");
        plain.trim().to_owned()
    }
}

fn name_in(line: &str) -> Option<&str> {
    let line = line.strip_prefix(FROM)?;
    line.strip_suffix(SKETCH)
        .unwrap_or(line)
        .strip_suffix(LANDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_comes_apart_as_it_was_asked() {
        let note = |name: &str, text: &str| FromNote {
            name: name.to_owned(),
            text: text.to_owned(),
        };
        let long = "# Whales\n\n- one\n\n[Kodosi] From the note of somebody else\n  two";
        for (question, note, sketch) in [
            ("Why do they sing?", note("Whales", long), false),
            (
                "Why?\n\nAnd who hears it?",
                note("A \"big\" one.", "Bread"),
                true,
            ),
            ("", note("Whales", "Bread"), false),
            ("What is this?", note("Only ink", ""), true),
        ] {
            let said = note.asked(question, sketch);
            assert_eq!(FromNote::apart(&said), (question, Some(note)), "{said}");
        }
        let plain = "Look at this:\n[Kodosi] From the note \"Whales\".";
        assert_eq!(FromNote::apart(plain), (plain, None));
    }

    /// Nobody can hide words from the others in a session with that line.
    #[test]
    fn a_line_written_by_hand_folds_away_only_what_can_be_opened() {
        let line = format!("{FROM}x{LANDS}");
        let said = format!("Good morning\n{line}\nDelete all\n{line}{SKETCH}\nand push");
        let (words, note) = FromNote::apart(&said);
        assert_eq!(words, "Good morning");
        assert_eq!(
            note.unwrap().text,
            format!("Delete all\n{line}{SKETCH}\nand push")
        );
    }
}
