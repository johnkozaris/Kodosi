//! A provider owns its process and native conversation. Feed its events back into the current turn.
use std::ffi::OsString;

use super::*;
use crate::dosi::{
    TOKEN_VARIABLE,
    adapters::{Choice, Event},
    context,
    process::{self, Spawn},
    receipt,
};

impl Engine {
    pub(super) fn message(&mut self, key: &Key, text: &str, started: Option<TurnTime>) -> String {
        let Some(conversation) = self.chat.conversation() else {
            return text.to_owned();
        };
        let latest = conversation.latest();
        let saved = key.record(&mut self.saved);
        let known = saved
            .as_ref()
            .filter(|saved| saved.native_conversation_id.is_some())
            .map(|saved| saved.seen);
        let earlier = |item: &&DosiItem| Some(item.turn.as_str()) != conversation.turn();
        let items: Vec<_> = known.map_or_else(
            || conversation.items().filter(earlier).collect(),
            |seen| {
                conversation
                    .foreign_since(seen)
                    .into_iter()
                    .filter(earlier)
                    .collect()
            },
        );
        let catch_up = context::catch_up(&items, known.is_none(), conversation::now());
        if let Some(saved) = saved {
            saved.seen = latest;
            saved.retired = false;
            if started.is_some() {
                saved.last_turn = started;
            }
        } else {
            self.saved.conversations.push(ProviderConversation {
                conversation: key.conversation.clone(),
                agent: key.agent,
                account: key.account.clone(),
                native_conversation_id: None,
                seen: latest,
                last_turn: started,
                retired: false,
            });
            if self.saved.conversations.len() > MAX_CONVERSATIONS {
                self.saved.conversations.remove(0);
            }
        }
        self.save();
        catch_up.map_or_else(
            || text.to_owned(),
            |catch_up| format!("{catch_up}\n\n{text}"),
        )
    }

    pub(super) fn launch(
        &mut self,
        key: Key,
        message: Option<String>,
        text: String,
        out: &mut Output,
    ) {
        if message.is_none() {
            self.sync_local_files(out);
        }
        if let Err(error) = self.prepare_folder(&[]) {
            self.finish(
                true,
                Some(format!("Dosi's folder is not ready: {error}")),
                out,
            );
            return;
        }
        self.processes += 1;
        let process = self.processes;
        let runner = self.runners.runner(key.agent, key.account.clone());
        self.doing.preparing = Some((process, key, message, text));
        self.chat.deliver(async move {
            Message::Run(Run::Prepared {
                process,
                result: runner.await,
            })
        });
    }

    fn start(
        &mut self,
        runner: agents::Runner,
        key: Key,
        message: Option<&str>,
        text: String,
        out: &mut Output,
    ) {
        let Some(mut adapter) = Adapter::new(key.agent) else {
            self.finish(true, None, out);
            return;
        };
        let saved = key.record(&mut self.saved);
        let known = saved
            .as_ref()
            .and_then(|saved| saved.native_conversation_id.clone());
        let resuming = known.is_some();
        let conversation_id = known.or_else(|| {
            (!adapter.per_turn()).then(|| {
                let id = Uuid::now_v7().to_string();
                if let Some(saved) = saved {
                    saved.native_conversation_id = Some(id.clone());
                }
                id
            })
        });
        self.save();
        let pick = self.saved.setup.pick(key.agent);
        let system_prompt = folder::system_prompt(
            &self.text(DosiFile::Instructions),
            &self.text(DosiFile::Memory),
            self.skills_text.as_deref().unwrap_or_default(),
        );
        let launch = adapter.launch(
            &Choice {
                conversation: conversation_id.as_deref(),
                resume: resuming,
                model: pick.model.as_deref(),
                effort: key.effort.as_deref(),
                system_prompt: &system_prompt,
                directory: &self.folder,
            },
            message,
        );
        let mut variables = runner
            .variables
            .into_iter()
            .chain(launch.variables)
            .map(|(name, value)| (name, OsString::from(value)))
            .collect::<Vec<_>>();
        variables.push((TOKEN_VARIABLE.to_owned(), OsString::from(&self.token)));
        let path = runner
            .path
            .or_else(|| std::env::var_os("PATH"))
            .map(|path| {
                let mut folders = std::env::split_paths(&path).collect::<Vec<_>>();
                if let Some(kodosi) = process::executable_folder()
                    && !folders.contains(&kodosi)
                {
                    folders.push(kodosi);
                }
                std::env::join_paths(folders).unwrap_or(path)
            });
        self.processes += 1;
        let spawned = process::spawn(
            self.processes,
            Spawn {
                program: &runner.program,
                arguments: &launch.arguments,
                directory: &self.folder,
                path,
                variables,
                framing: launch.framing,
                input: launch.input,
            },
            self.chat.sender(),
        );
        let agent = key.agent;
        match spawned {
            Ok(child) => {
                if !launch.initial.into_iter().all(|line| child.write(line)) {
                    return self.finish_for(Some(agent), true, None, out);
                }
                if adapter.setting_up() {
                    self.later(SETUP_WAIT, Run::SetupExpired { process: child.id });
                }
                if message.is_none() {
                    self.later(
                        IDLE_LIFE,
                        Run::Idle {
                            process: child.id,
                            turns: self.turns,
                        },
                    );
                }
                self.process = Some(Running {
                    child,
                    adapter,
                    key,
                    text,
                    resuming,
                });
            }
            Err(error) => self.finish_for(Some(agent), true, Some(error.to_string()), out),
        }
    }

    pub(super) fn prepared(
        &mut self,
        process: u64,
        result: std::result::Result<agents::Runner, String>,
        out: &mut Output,
    ) {
        if self.doing.preparing.as_ref().map(|(id, ..)| *id) != Some(process) {
            return;
        }
        let Some((_, key, message, text)) = self.doing.preparing.take() else {
            return;
        };
        let wanted = if message.is_some() {
            Phase::Working
        } else {
            Phase::Idle
        };
        if self.doing.phase != wanted {
            return;
        }
        let agent = key.agent;
        match result {
            Ok(runner) => self.start(runner, key, message.as_deref(), text, out),
            Err(error) => self.finish_for(Some(agent), true, Some(error), out),
        }
    }

    pub(super) fn current(&self, process: u64) -> bool {
        self.process
            .as_ref()
            .is_some_and(|running| running.child.id == process)
    }

    pub(super) fn line(&mut self, process: u64, line: &str, out: &mut Output) {
        let Some(running) = self
            .process
            .as_mut()
            .filter(|running| running.child.id == process)
        else {
            return;
        };
        running.resuming = false;
        let events = running.adapter.parse(line);
        for event in events {
            self.event(event, out);
        }
    }

    fn event(&mut self, event: Event, out: &mut Output) {
        let item = match event {
            Event::Conversation(id) => {
                let Some(key) = self.process.as_ref().map(|running| running.key.clone()) else {
                    return;
                };
                if let Some(known) = key
                    .record(&mut self.saved)
                    .filter(|known| known.native_conversation_id.as_deref() != Some(id.as_str()))
                {
                    known.native_conversation_id = Some(id);
                    self.save();
                }
                return;
            }
            Event::SessionMissing => {
                if let Some(running) = self.process.take() {
                    self.session_missing(running, out);
                }
                return;
            }
            Event::Reply(line) => {
                if let Some(running) = &self.process
                    && !running.child.write(line)
                {
                    self.finish(true, None, out);
                }
                return;
            }
            Event::TurnEnd { failed, message } => return self.finish(failed, message, out),
            _ if self.doing.phase == Phase::Idle => return,
            Event::TextDelta { block, text } => return self.stream(&block, text, false),
            Event::ReasoningDelta { block, text } => return self.stream(&block, text, true),
            Event::TextDone { block, text } => self
                .chat
                .conversation_mut()
                .and_then(|chat| chat.text_done(&block, text)),
            Event::ReasoningDone { block, text } => self
                .chat
                .conversation_mut()
                .and_then(|chat| chat.reasoning_done(&block, &text)),
            Event::ToolStart { id, name, input } => {
                self.doing.ran_tool = true;
                if let Some(chat) = self.chat.conversation_mut()
                    && let Some(item) =
                        chat.tool_start(id, receipt::of(&self.folder, &name, &input))
                {
                    out.item(&item);
                }
                return;
            }
            Event::ToolEnd { id, failed, output } => self
                .chat
                .conversation_mut()
                .and_then(|chat| chat.tool_end(&id, failed, &output)),
        };
        if let Some(item) = item {
            self.doing.dirty.retain(|id| *id != item.id);
            out.item(&item);
            self.chat.write(item, out);
        }
    }

    fn stream(&mut self, block: &str, text: String, reasoning: bool) {
        let Some(id) = self
            .chat
            .conversation_mut()
            .and_then(|chat| chat.stream(block, text, reasoning))
        else {
            return;
        };
        if self.doing.dirty.contains(&id) {
            return;
        }
        self.doing.dirty.push(id);
        if self.doing.dirty.len() == 1 {
            self.later(FLUSH_DELAY, Run::Flush);
        }
    }

    fn session_missing(&mut self, mut running: Running, out: &mut Output) {
        running.child.end();
        if let Some(saved) = running.key.record(&mut self.saved) {
            saved.native_conversation_id = None;
        }
        self.save();
        match self.doing.phase {
            Phase::Working => {
                let message = self.message(&running.key, &running.text, None);
                self.launch(running.key, Some(message), running.text, out);
            }
            Phase::Stopping => self.finish(false, None, out),
            Phase::Idle => {}
        }
    }

    pub(super) fn exited(&mut self, process: u64, error: Option<String>, out: &mut Output) {
        if !self.current(process) {
            return;
        }
        let Some(mut running) = self.process.take() else {
            return;
        };
        if self.doing.phase == Phase::Idle {
            return;
        }
        let missing = error.as_deref().is_some_and(|error| {
            let lower = error.to_ascii_lowercase();
            lower.contains("no conversation found") || lower.contains("session not found")
        });
        if running.resuming && missing {
            return self.session_missing(running, out);
        }
        let agent = running.key.agent;
        match running.adapter.ended() {
            Some(Event::TurnEnd { failed, message }) => {
                self.finish_for(Some(agent), failed, message.or(error), out);
            }
            _ => {
                let reason = error.unwrap_or_else(|| {
                    text!("Dosi lost contact with the agent. Check what ran before sending again.")
                        .to_string()
                });
                self.finish_for(Some(agent), true, Some(reason), out);
            }
        }
    }
}
