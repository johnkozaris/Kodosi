//! What the speech service understood, as the apps and the files of a meeting get it.

use serde::Deserialize;

use super::{Frame, ListenWord, Result, language, listen::Response, unavailable};

const MAX_WORDS: usize = 64 * 1024;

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
            if matches!(token.text.as_str(), "<end>" | "<fin>") {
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
        if response.final_audio_proc_ms > crate::protocol::MAX_LISTEN_TIME {
            return Err(unavailable());
        }
        let mut words = Vec::<ListenWord>::new();
        for token in response.tokens.into_iter().filter(|t| t.is_final) {
            if matches!(token.text.as_str(), "<end>" | "<fin>") {
                continue;
            }
            if token.text.trim().is_empty() {
                self.space = true;
                continue;
            }
            let speaker = if let Some(name) = token.speaker {
                if name.len() > 64 {
                    return Err(unavailable());
                }
                match self.speakers.iter().position(|s| s == &name) {
                    Some(n) => Some(n as u8),
                    None if self.speakers.len() < usize::from(u8::MAX) => {
                        self.speakers.push(name);
                        Some((self.speakers.len() - 1) as u8)
                    }
                    None => None,
                }
            } else {
                None
            };
            let start = token.start_ms.unwrap_or(self.last);
            let end = token.end_ms.unwrap_or(start).max(start);
            if start > crate::protocol::MAX_LISTEN_TIME || end > crate::protocol::MAX_LISTEN_TIME {
                return Err(unavailable());
            }
            self.last = self.last.max(end);
            let mut text = token.text;
            if std::mem::take(&mut self.space) && !text.starts_with(char::is_whitespace) {
                text.insert(0, ' ');
            }
            if text.len() > 400 {
                return Err(unavailable());
            }
            if let Some(last) = words.last_mut()
                && last.speaker == speaker
                && !text.starts_with(char::is_whitespace)
                && last.text.len() + text.len() <= 400
                && start.saturating_sub(last.end) < 150
            {
                last.text.push_str(&text);
                last.end = end;
            } else {
                words.push(ListenWord {
                    text,
                    start,
                    end,
                    speaker,
                });
            }
        }
        if !words.is_empty()
            || response.finished
            || response.final_audio_proc_ms >= self.until.saturating_add(500)
        {
            for chunk in words.chunks(400) {
                self.until = self.until.max(chunk.last().map_or(0, |w| w.end));
                output(Frame::Heard {
                    words: chunk.to_vec(),
                    until: self.until,
                })?;
            }
            if response.final_audio_proc_ms > self.until {
                self.until = response.final_audio_proc_ms;
                output(Frame::Heard {
                    words: vec![],
                    until: self.until,
                })?;
            }
        }
        Ok(())
    }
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
