//! What the speech service understood, as the apps and the files of a meeting get it.

use serde::Deserialize;

use super::{Frame, ListenWord, MAX_LISTEN_TIME, Result, language, listen::Response, unavailable};

const MAX_WORDS: usize = 64 * 1024;
const MOST_WORD_BYTES: usize = 400;
const MOST_WORDS_AT_ONCE: usize = 400;
/// Milliseconds, as all times here.
const PAUSE_WITHIN_A_WORD: u32 = 150;
const SILENCE_TOLD_EVERY: u32 = 500;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Token {
    pub text: String,
    pub start_ms: Option<u32>,
    pub end_ms: Option<u32>,
    pub is_final: bool,
    pub speaker: Option<String>,
    pub language: Option<String>,
}

impl Token {
    /// The service marks where a sentence ends, and where it is done with what it had.
    fn is_mark(&self) -> bool {
        matches!(self.text.as_str(), "<end>" | "<fin>")
    }
}

#[derive(Default)]
pub(super) struct Words {
    confirmed: String,
    preview: String,
    first: Option<u32>,
    last: u32,
    languages: Vec<(String, usize)>,
    speakers: Vec<String>,
    space: bool,
    until: u32,
}

impl Words {
    fn phrase(&mut self, settled: bool, preview_first: Option<u32>, preview_end: u32) -> Frame {
        let mut text = self.confirmed.clone();
        text.push_str(&self.preview);
        let detected = self
            .languages
            .iter()
            .max_by_key(|(_, n)| *n)
            .map_or("", |(code, _)| code.as_str());
        let language = if settled && !detected.is_empty() {
            language(&text, detected)
        } else {
            detected
        };
        let phrase = Frame::Words {
            text,
            settled,
            start: self.first.or(preview_first).unwrap_or(self.last),
            end: self.last.max(preview_end),
            language: language.to_owned(),
        };
        if settled {
            self.confirmed.clear();
            self.preview.clear();
            self.languages.clear();
            self.first = None;
        }
        phrase
    }

    pub(super) fn dictation(
        &mut self,
        tokens: Vec<Token>,
        output: &mut impl FnMut(Frame) -> Result<()>,
    ) -> Result<()> {
        let had_preview = !self.preview.is_empty();
        self.preview.clear();
        let mut changed = had_preview;
        let mut preview_first = None;
        let mut preview_end = 0;
        for token in tokens {
            if token.is_mark() {
                if token.is_final {
                    output(self.phrase(true, None, 0))?;
                    preview_first = None;
                    preview_end = 0;
                    changed = false;
                }
                continue;
            }
            if token.is_final {
                if let Some(start) = token.start_ms {
                    self.first.get_or_insert(start);
                }
                self.last = self.last.max(token.end_ms.unwrap_or_default());
                if let Some(language) = token.language.filter(|s| s.len() == 2) {
                    if let Some((_, count)) =
                        self.languages.iter_mut().find(|(l, _)| l == &language)
                    {
                        *count += token.text.chars().count();
                    } else if self.languages.len() < 64 {
                        self.languages.push((language, token.text.chars().count()));
                    }
                }
                self.confirmed.push_str(&token.text);
            } else {
                if let Some(start) = token.start_ms {
                    preview_first.get_or_insert(start);
                }
                preview_end = preview_end.max(token.end_ms.unwrap_or_default());
                self.preview.push_str(&token.text);
            }
            if self.confirmed.len() + self.preview.len() > MAX_WORDS {
                return Err(unavailable());
            }
            changed = true;
        }
        if changed {
            output(self.phrase(false, preview_first, preview_end))?;
        }
        Ok(())
    }

    pub(super) fn meeting(
        &mut self,
        response: Response,
        output: &mut impl FnMut(Frame) -> Result<()>,
    ) -> Result<()> {
        let heard = response.final_audio_proc_ms;
        if heard > MAX_LISTEN_TIME {
            return Err(unavailable());
        }
        let mut words = Vec::<ListenWord>::new();
        for token in response.tokens.into_iter().filter(|token| token.is_final) {
            let Some(word) = self.word(token)? else {
                continue;
            };
            match words.last_mut().filter(|last| goes_on(last, &word)) {
                Some(last) => {
                    last.text.push_str(&word.text);
                    last.end = word.end;
                }
                None => words.push(word),
            }
        }
        let quiet = heard < self.until.saturating_add(SILENCE_TOLD_EVERY);
        if words.is_empty() && !response.finished && quiet {
            return Ok(());
        }
        for chunk in words.chunks(MOST_WORDS_AT_ONCE) {
            self.until = self.until.max(chunk.last().map_or(0, |word| word.end));
            output(Frame::Heard {
                words: chunk.to_vec(),
                until: self.until,
            })?;
        }
        if heard > self.until {
            self.until = heard;
            output(Frame::Heard {
                words: vec![],
                until: self.until,
            })?;
        }
        Ok(())
    }

    /// The word of a token, with its place in the recording. None for a mark or a space, which goes
    /// before the next word.
    fn word(&mut self, token: Token) -> Result<Option<ListenWord>> {
        if token.is_mark() {
            return Ok(None);
        }
        if token.text.trim().is_empty() {
            self.space = true;
            return Ok(None);
        }
        let speaker = token.speaker.map(|name| self.speaker(name)).transpose()?;
        let start = token.start_ms.unwrap_or(self.last);
        let end = token.end_ms.unwrap_or(start).max(start);
        if end > MAX_LISTEN_TIME {
            return Err(unavailable());
        }
        self.last = self.last.max(end);
        let mut text = token.text;
        if std::mem::take(&mut self.space) && !text.starts_with(char::is_whitespace) {
            text.insert(0, ' ');
        }
        if text.len() > MOST_WORD_BYTES {
            return Err(unavailable());
        }
        Ok(Some(ListenWord {
            text,
            start,
            end,
            speaker: speaker.flatten(),
        }))
    }

    /// The number of a speaker, in the order in which they spoke first. None beyond what a file can hold.
    fn speaker(&mut self, name: String) -> Result<Option<u8>> {
        if name.len() > 64 {
            return Err(unavailable());
        }
        let known = self.speakers.iter().position(|speaker| *speaker == name);
        let number = known.unwrap_or(self.speakers.len());
        if number == usize::from(u8::MAX) {
            return Ok(None);
        }
        if known.is_none() {
            self.speakers.push(name);
        }
        Ok(Some(number as u8))
    }
}

/// Whether a token is the rest of the word before it.
fn goes_on(last: &ListenWord, next: &ListenWord) -> bool {
    last.speaker == next.speaker
        && !next.text.starts_with(char::is_whitespace)
        && last.text.len() + next.text.len() <= MOST_WORD_BYTES
        && next.start.saturating_sub(last.end) < PAUSE_WITHIN_A_WORD
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn revised_fragments_are_replaced_and_finalized_only_once() {
        let mut words = Words::default();
        let mut heard = Vec::new();
        for input in [
            json!([{"text":"Καλη","is_final":true},{"text":"foo"}]),
            json!([{"text":"μέρα ","is_final":true},{"text":"你好","is_final":true},{"text":"<fin>","is_final":true}]),
        ] {
            words
                .dictation(serde_json::from_value(input).unwrap(), &mut |frame| {
                    if let Frame::Words { text, settled, .. } = frame {
                        heard.push((text, settled));
                    }
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(
            heard,
            [("Καληfoo".into(), false), ("Καλημέρα 你好".into(), true)]
        );
    }

    #[test]
    fn only_final_speaker_tokens_and_confirmed_time_reach_the_file() {
        let mut words = Words::default();
        let mut got = Vec::new();
        let reply = serde_json::from_value(json!({"final_audio_proc_ms":501,"total_audio_proc_ms":900,"tokens":[
            {"text":"Hel","is_final":true,"speaker":"5","start_ms":0,"end_ms":120},
            {"text":"lo","is_final":true,"speaker":"5","start_ms":120,"end_ms":200},
            {"text":" ","is_final":true},{"text":"there","speaker":"3","is_final":true,"start_ms":200,"end_ms":501},
            {"text":" discarded","speaker":"5","is_final":false}
        ]})).unwrap();
        words
            .meeting(reply, &mut |frame| {
                if let Frame::Heard { words, until } = frame {
                    assert_eq!(until, 501);
                    got.extend(words.into_iter().map(|word| (word.text, word.speaker)));
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(got, [("Hello".into(), Some(0)), (" there".into(), Some(1))]);
    }
}
