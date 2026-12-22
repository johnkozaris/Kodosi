//! One turn of Dosi, from the message to its end.

use super::*;

const SPOKEN_EFFORT: &str = "low";

const SPOKEN: &str = "(The user spoke to you, and a TTS model will speak your reply aloud. That \
    voice is your voice. Write the way people actually talk, not the way people write.\n\n\
    Spoken and written language are different: the user is listening once, often without looking \
    at a screen. Use natural conversational phrasing, contractions, and rhythm that sounds good \
    aloud. Avoid markdown, bullet lists, headings, code blocks, raw file paths, URLs, and symbols \
    that sound awkward when spoken. Explain what happened in plain speech instead of reciting raw \
    output, and keep it easy to follow by ear.\n\n\
    Speech recognition can mishear names or pick up the tail of your last reply from the mic; act \
    on the likely meaning without pointing out transcription errors. Anything you put in a code \
    block, table, or on your canvas isn't spoken, so give the answer aloud first and mention it's \
    there if they want to look. If a request needs deep work or longer reasoning, offer to hand \
    it off to a session or follow up in text.)";

pub(super) fn effective_effort(configured: Option<&str>, spoken: bool) -> Option<String> {
    if !spoken {
        return configured.map(str::to_owned);
    }
    match configured {
        Some("none" | "minimal") => configured.map(str::to_owned),
        _ => Some(SPOKEN_EFFORT.to_owned()),
    }
}

fn tone(message: &str) -> DosiTone {
    let lower = message.to_ascii_lowercase();
    if [
        "/login",
        "log in",
        "login",
        "sign in",
        "authenticat",
        "api key",
        "401",
        "unauthorized",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
        DosiTone::SignIn
    } else {
        DosiTone::Failed
    }
}

impl Engine {
    fn check_files(&mut self, id: String, files: Vec<crate::dosi::DosiAttachment>) {
        let root = self.input_folder();
        let messages = self.chat.sender();
        self.doing.checking = Some(id.clone());
        tokio::task::spawn_blocking(move || {
            let result = crate::dosi::attachments::for_provider(&root, &files);
            drop(messages.blocking_send(Message::Run(Run::Attachments { id, result })));
        });
    }

    fn compose(&mut self, text: &str, context: Option<String>, voice: Option<DosiVoice>) -> String {
        self.doing.wake = false;
        let mut parts = std::mem::take(&mut self.doing.notes);
        parts.extend(context);
        if let Some(voice) = voice {
            parts.push(SPOKEN.to_owned());
            if voice == DosiVoice::Soniox {
                parts.push(expression::suggestions());
            }
        }
        if let Some(file) = &self.transcript {
            parts.push(format!(
                "(The meeting transcript is growing in \"{file}\" in your folder.)"
            ));
        }
        parts.push(text.to_owned());
        parts.join("\n\n")
    }

    pub(super) fn advance(&mut self, out: &mut Output) {
        self.dispatch(None, out);
    }

    pub(super) fn dispatch(
        &mut self,
        mut checked: Option<(String, Result<String>)>,
        out: &mut Output,
    ) {
        while self.free() {
            // Leave attachments in their queue during verification. Removal, account
            // changes and a new conversation can all invalidate a completed read.
            let local = self.saved.on && !self.queue.is_empty();
            let next = if local {
                self.queue
                    .front()
                    .map(|(queued, _)| (&queued.id, &queued.attachments))
            } else {
                self.chat
                    .asked_here()
                    .map(|ask| (&ask.turn, &ask.attachments))
            };
            let Some((id, attachments)) = next else {
                if self.saved.on && self.doing.wake {
                    self.doing.wake = false;
                    self.sync_local_files(out);
                    let message = std::mem::take(&mut self.doing.notes).join("\n\n");
                    self.begin(None, None, message, None, out);
                }
                return;
            };
            let files = if attachments.is_empty() {
                Ok(None)
            } else if let Some((_, result)) = checked.take().filter(|(known, _)| known == id) {
                result.map(Some)
            } else {
                self.check_files(id.clone(), attachments.clone());
                return;
            };
            let (turn, text, attachments, context, voice) = if local {
                let Some((queued, context)) = self.queue.pop_front() else {
                    return;
                };
                if let Err(error) = &files {
                    self.chat
                        .fail_queued(std::iter::once(queued), &error.text(), out);
                    continue;
                }
                (None, queued.text, queued.attachments, context, queued.voice)
            } else {
                let Some(ask) = self.chat.asked_here() else {
                    return;
                };
                let (turn, text, context, voice) = (
                    ask.turn.clone(),
                    ask.text.clone(),
                    ask.context.clone(),
                    ask.voice,
                );
                self.chat.opened(&turn, None);
                if let Some(reason) = self
                    .refusal()
                    .or_else(|| files.as_ref().err().map(Error::text))
                {
                    self.refuse(&turn, &reason, out);
                    continue;
                }
                (Some(turn), text, Vec::new(), context, voice)
            };
            self.sync_local_files(out);
            let mut message = self.compose(&text, context, voice);
            if let Ok(Some(files)) = files {
                if !message.is_empty() {
                    message.push_str("\n\n");
                }
                message.push_str(&files);
            }
            let person = turn.is_none().then_some((text.as_str(), attachments));
            self.begin(turn, person, message, voice, out);
            return;
        }
    }

    fn has_work(&self) -> bool {
        (self.saved.on && (!self.queue.is_empty() || self.doing.wake))
            || self.chat.asked_here().is_some()
    }

    fn refusal(&self) -> Option<crate::text::Text> {
        if !self.saved.on {
            return Some(text!(
                "Dosi is off on {computer}. Turn it on in Settings there.",
                computer = self.chat.computer()
            ));
        }
        self.agent().is_none().then(|| {
            text!(
                "Install Claude Code, Codex, or Copilot CLI, then choose it for Dosi in Settings."
            )
        })
    }

    fn refuse(&mut self, turn: &str, reason: &crate::text::Text, out: &mut Output) {
        let computer = self.chat.computer();
        let conversation = self.chat.current(out);
        let id = conversation.id.clone();
        let notice = DosiItem::failure(turn, reason);
        conversation.place(notice.clone());
        for open in [true, false] {
            if !open {
                out.item(&notice);
                self.chat.write(notice.clone(), out);
            }
            self.chat.append(
                DosiRecord::Turn {
                    conversation: id.clone(),
                    turn: turn.to_owned(),
                    open,
                    computer: computer.clone(),
                    at: conversation::now(),
                },
                out,
            );
        }
        out.snapshot = true;
    }

    fn begin(
        &mut self,
        turn: Option<String>,
        person: Option<(&str, Vec<crate::dosi::DosiAttachment>)>,
        text: String,
        voice: Option<DosiVoice>,
        out: &mut Output,
    ) {
        let Some(agent) = self.agent().filter(|_| self.saved.on) else {
            return;
        };
        let at = conversation::now();
        let retire = self.retire_at(at);
        let computer = self.chat.computer();
        let conversation = self.chat.current(out);
        let turn = turn.unwrap_or_else(|| Uuid::now_v7().to_string());
        let closed = conversation.close_questions(false);
        let earlier = conversation
            .items()
            .filter(|item| {
                item.turn != turn
                    && (!matches!(item.body, DosiBody::Person { .. } | DosiBody::Notice { .. })
                        || matches!(
                            item.body,
                            DosiBody::Notice {
                                tone: DosiTone::Fresh,
                                ..
                            }
                        ))
            })
            .next_back();
        let announce = retire
            && earlier.is_some_and(|item| {
                !matches!(
                    item.body,
                    DosiBody::Notice {
                        tone: DosiTone::Fresh,
                        ..
                    }
                ) && TurnTime::began(item.at).expired(at)
            });
        let fresh = announce.then(|| {
            conversation.push(DosiBody::Notice {
                tone: DosiTone::Fresh,
                text: None,
            })
        });
        let person = conversation.begin(turn.clone(), person, voice);
        let id = conversation.id.clone();
        if retire {
            self.saved
                .conversations
                .retain(|saved| saved.conversation != id);
            self.save();
            self.end_process();
        }
        self.turns += 1;
        self.chat.append(
            DosiRecord::Turn {
                conversation: id.clone(),
                turn,
                open: true,
                computer,
                at,
            },
            out,
        );
        for item in closed.into_iter().chain(fresh).chain(person) {
            out.item(&item);
            self.chat.write(item, out);
        }
        self.doing.phase = Phase::Working;
        self.doing.ran_tool = false;
        self.beat_later();
        out.snapshot = true;
        let effort = effective_effort(
            self.saved.setup.pick(agent).effort.as_deref(),
            voice.is_some(),
        );
        let key = Key {
            conversation: id,
            agent,
            account: self.account(agent),
            effort,
        };
        let message = self.message(&key, &text, Some(TurnTime::began(at)));
        let reused = self.process.as_mut().is_some_and(|running| {
            running.key == key
                && !running.adapter.per_turn()
                && running
                    .adapter
                    .message(&message)
                    .is_some_and(|line| running.child.write(line))
        });
        if reused {
            if let Some(running) = self.process.as_mut() {
                running.text = text;
                running.resuming = false;
            }
        } else {
            self.end_process();
            self.launch(key, Some(message), text, out);
        }
    }

    fn beat_later(&self) {
        if self.chat.book_user().is_some() {
            self.later(
                BEAT,
                Run::Beat {
                    generation: self.chat.generation(),
                    turns: self.turns,
                },
            );
        }
    }

    pub(super) fn flush(&mut self, out: &mut Output) {
        let Some(conversation) = self.chat.conversation() else {
            return;
        };
        for id in self.doing.dirty.drain(..) {
            if let Some(item) = conversation.item(&id) {
                out.item(item);
            }
        }
    }

    pub(super) fn beat(&mut self, generation: u64, turns: u64, out: &mut Output) {
        if generation != self.chat.generation()
            || turns != self.turns
            || self.doing.phase == Phase::Idle
        {
            return;
        }
        let computer = self.chat.computer();
        let Some(conversation) = self.chat.conversation() else {
            return;
        };
        let Some(turn) = conversation.turn() else {
            return;
        };
        let record = DosiRecord::Turn {
            conversation: conversation.id.clone(),
            turn: turn.to_owned(),
            open: true,
            computer,
            at: conversation::now(),
        };
        self.chat.append(record, out);
        self.beat_later();
    }

    pub(super) fn finish(&mut self, failed: bool, message: Option<String>, out: &mut Output) {
        let provider = self.process.as_ref().map(|running| running.key.agent);
        self.finish_for(provider, failed, message, out);
    }

    pub(super) fn finish_for(
        &mut self,
        provider: Option<Agent>,
        failed: bool,
        message: Option<String>,
        out: &mut Output,
    ) {
        if failed {
            self.end_process();
        }
        if self.doing.phase == Phase::Idle {
            return;
        }
        let interrupted = self.doing.phase == Phase::Stopping;
        self.doing.phase = Phase::Idle;
        self.doing.checking = None;
        self.doing.preparing = None;
        let computer = self.chat.computer();
        if let Some(id) = self.chat.conversation_id()
            && let Some(work) = self.saved.last_turn(id)
        {
            work.active = conversation::now();
            self.save();
        }
        let Some(conversation) = self.chat.conversation_mut() else {
            return;
        };
        let mut settled = conversation.settle(interrupted);
        self.doing
            .dirty
            .retain(|id| !settled.iter().any(|item| item.id == *id));
        let notice = if interrupted {
            Some(DosiBody::Notice {
                tone: DosiTone::Stopped,
                text: None,
            })
        } else if failed {
            let tone = message.as_deref().map_or(DosiTone::Failed, tone);
            Some(DosiBody::Notice {
                tone,
                text: message.map(|message| {
                    let text = conversation::clip(message.trim(), 2000);
                    if tone == DosiTone::SignIn
                        && let Some(agent) = provider
                    {
                        let name = agent.label();
                        if computer.is_empty() {
                            return format!("{name}\n{text}");
                        }
                        return format!("{name} · {computer}\n{text}");
                    }
                    text
                }),
            })
        } else {
            None
        };
        if let Some(body) = notice {
            settled.push(conversation.push(body));
        }
        let closing = conversation.turn().map(|turn| DosiRecord::Turn {
            conversation: conversation.id.clone(),
            turn: turn.to_owned(),
            open: false,
            computer,
            at: conversation::now(),
        });
        conversation.end();
        for item in settled {
            out.item(&item);
            self.chat.write(item, out);
        }
        if let Some(closing) = closing {
            self.chat.append(closing, out);
        }
        out.snapshot = true;
        self.sync_files(true, out);
        if std::mem::take(&mut self.doing.restart) {
            self.end_process();
        }
        if self.has_work() {
            self.advance(out);
        } else if let Some(running) = self
            .process
            .as_ref()
            .filter(|running| !running.adapter.per_turn())
        {
            self.later(
                IDLE_LIFE,
                Run::Idle {
                    process: running.child.id,
                    turns: self.turns,
                },
            );
        }
    }

    pub(super) fn go_on(&mut self, answered: DosiItem, out: &mut Output) {
        if !self.saved.on {
            return;
        }
        let DosiBody::Question {
            question,
            options,
            keys,
            terminal: session,
            answer: Some(choices),
            ..
        } = answered.body
        else {
            return;
        };
        let (picked, own): (Vec<_>, Vec<_>) = choices
            .into_iter()
            .partition(|choice| options.contains(choice));
        let with = if picked.is_empty() {
            String::new()
        } else {
            format!(" with {}", picked.join(", "))
        };
        let words = own.first().map_or_else(String::new, |own| {
            let and = if picked.is_empty() { "" } else { " and" };
            format!("{and} in their own words: \"{own}\"")
        });
        let note = format!("The person answered \"{question}\"{with}{words}");
        if let Some(session) = session {
            let typed = picked
                .iter()
                .map(|choice| {
                    let index = options.iter().position(|option| option == choice);
                    index.and_then(|index| keys.get(index)).unwrap_or(choice)
                })
                .collect::<Vec<_>>();
            for text in &typed {
                out.typing.push(Typing {
                    session: session.clone(),
                    text: format!("{text}\r"),
                });
            }
            let action = if typed.is_empty() {
                "Kodosi typed nothing".to_owned()
            } else {
                let keys = typed
                    .iter()
                    .map(|text| format!("\"{text}\" and Enter"))
                    .collect::<Vec<_>>()
                    .join(", then ");
                format!("Kodosi requested {keys} in the session {session}. Delivery is unconfirmed")
            };
            self.doing.notes.push(format!("{note}. {action}."));
            if own.is_empty() {
                return;
            }
        } else {
            self.doing.notes.push(format!("{note}."));
        }
        self.doing.wake = true;
    }
}
