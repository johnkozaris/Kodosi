use super::conversation::{MAX_TEXT_BYTES, append_clipped};
use crate::speech::Emotion;

const SUGGESTIONS: [(Emotion, &str); 6] = [
    (Emotion::Warm, "a greeting or encouragement"),
    (Emotion::Excited, "genuinely good news"),
    (Emotion::Reassuringly, "someone who's worried"),
    (Emotion::Serious, "an important warning"),
    (Emotion::Curious, "genuine curiosity"),
    (Emotion::Chuckles, "an occasional joke"),
];

pub(super) fn suggestions() -> String {
    let choices = SUGGESTIONS
        .iter()
        .map(|(emotion, when)| format!("{} for {when}", emotion.tag()))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "(For this spoken reply only, stay neutral by default. Most replies need no voice cue. \
         If it feels natural, you may start the reply with one cue followed by a space: {choices}. \
         Use only these exact English spellings, even in other languages. Never use a second cue \
         or put one anywhere else.)"
    )
}

#[derive(Default)]
pub(super) struct Cues {
    pending: String,
    code: bool,
}

impl Cues {
    pub(super) fn append(
        &mut self,
        text: &mut String,
        emotion: &mut Option<Emotion>,
        mut more: String,
        live: bool,
    ) -> bool {
        if !self.pending.is_empty() {
            more.insert_str(0, &self.pending);
            self.pending.clear();
        }
        for mut part in more.split_inclusive(char::is_whitespace) {
            if !self.code
                && part.starts_with('[')
                && (text.is_empty() || text.ends_with(char::is_whitespace))
            {
                // A complete tag can still turn out to be a Markdown link in the next delta.
                if live
                    && SUGGESTIONS
                        .iter()
                        .any(|(cue, _)| cue.tag().starts_with(part))
                {
                    self.pending.push_str(part);
                    break;
                }
                if let Some((cue, rest)) = SUGGESTIONS.iter().find_map(|(cue, _)| {
                    let rest = part.strip_prefix(cue.tag())?;
                    (rest.is_empty()
                        || rest.starts_with(char::is_whitespace)
                        || rest.starts_with(char::is_alphanumeric))
                    .then_some((*cue, rest))
                }) {
                    if text.trim().is_empty() {
                        emotion.get_or_insert(cue);
                        text.clear();
                    }
                    part = rest.trim_start();
                }
            }
            if append_clipped(text, part, MAX_TEXT_BYTES) {
                return true;
            }
            self.code ^= part.matches('`').count() % 2 == 1;
        }
        false
    }
}
