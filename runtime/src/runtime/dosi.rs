use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::time::{Duration, Instant};
use uuid::Uuid;

use super::{MAX_JOBS, Runtime, asking::Question};
use crate::{
    Command, Error, Event, EventBody, Result,
    dosi::{DosiComputer, DosiContext, DosiLive},
    network,
    protocol::{SessionEntry, SessionKind},
};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(30);
static SENDING_FILES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// Brings a file to the computer where Dosi runs.
pub(super) type Keep = Box<
    dyn Fn(crate::terminal::SentFile) -> BoxFuture<'static, Result<crate::dosi::DosiAttachment>>
        + Send
        + Sync,
>;

fn keep_there(remote: crate::terminal::RemoteTerminal) -> Keep {
    Box::new(move |file| {
        let remote = remote.clone();
        Box::pin(async move {
            let attachment = crate::dosi::DosiAttachment {
                name: file.name.clone(),
                sha256: file.sha256(),
            };
            let confirmed = remote.send_file(file, network::FileUse::Dosi).await?;
            (confirmed == attachment.sha256).ok_or(Error::Stale)?;
            Ok(attachment)
        })
    })
}

#[derive(Default)]
pub(super) struct Watch {
    turn: Option<String>,
    version: Option<u64>,
    question: Question,
}

impl Runtime {
    pub(super) fn dosi_canvases(&self) -> Vec<&SessionEntry> {
        let entries = self.remotes.values().filter(|entry| entry.dosi);
        let mut canvases = entries.chain(self.own_dosi_canvas()).collect::<Vec<_>>();
        canvases.sort_by_cached_key(|entry| {
            (
                entry.kind == SessionKind::Remote,
                entry.host_name.as_deref().map(str::to_lowercase),
                entry.id.as_str(),
            )
        });
        canvases
    }

    pub(super) fn dosi_canvases_event(&self, canvases: Vec<SessionEntry>) -> Event {
        Event {
            account_user_id: self.scope.user.clone(),
            account_epoch: self.scope.epoch,
            event: EventBody::DosiCanvases { canvases },
            recipient: None,
        }
    }

    pub(super) fn tell_dosi_canvases(&mut self) {
        let current = self.dosi_canvases();
        if self
            .dosi_canvases_told
            .as_ref()
            .is_some_and(|last| current.iter().copied().eq(last))
        {
            return;
        }
        let canvases = current.into_iter().cloned().collect::<Vec<_>>();
        self.dosi_canvases_told = Some(canvases.clone());
        self.send_event(self.dosi_canvases_event(canvases));
    }

    /// The canvas of the computer where Dosi runs, and how a file gets there.
    fn dosi_files(&self, device: Option<&str>) -> Result<(Uuid, Keep)> {
        let own = self.network.identity().map(|identity| identity.device_id);
        if (device.is_none() || device == own.as_deref())
            && let Some(here) = self.dosi_files_here()?
        {
            return Ok(here);
        }
        let unreachable = || {
            Error::Text(text!(
                "Connect to Dosi's computer to send attachments. Your draft was not sent."
            ))
        };
        let device = device.ok_or_else(unreachable)?;
        let (id, _) = self
            .remotes
            .iter()
            .find(|(_, entry)| {
                entry.dosi
                    && entry.is_owner
                    && self.scope.user.is_some()
                    && entry.owner_user_id == self.scope.user
                    && entry.host_device_id.as_deref() == Some(device)
            })
            .ok_or_else(unreachable)?;
        self.reachable(*id).map_err(|_| unreachable())?;
        let remote = self.remote(*id).ok_or_else(unreachable)?;
        Ok((*id, keep_there(remote.clone())))
    }

    fn prepare_dosi_files(&mut self, command: &Command) -> Result<()> {
        let Command::DosiSend {
            pictures,
            files,
            device,
            ..
        } = command
        else {
            return Err(Error::NotFound);
        };
        let (canvas, keep) = self.dosi_files(device.as_deref())?;
        self.job_capacity()?;
        let permit = SENDING_FILES.try_acquire().map_err(|_| Error::Busy)?;
        let (pictures, files, command) = (pictures.clone(), files.clone(), command.clone());
        let conversation = self.dosi_chat().conversation_id().map(str::to_owned);
        let keeping = async move {
            let _permit = permit;
            let attached = tokio::task::spawn_blocking(move || {
                crate::terminal::Attached::read(&pictures, &files)
            })
            .await
            .map_err(|error| Error::Other(format!("The message was not read: {error}")))??;
            let mut refs = Vec::new();
            for file in attached
                .pictures
                .into_iter()
                .map(crate::terminal::Picture::into_file)
                .chain(attached.files)
            {
                refs.push(keep(file).await?);
            }
            Ok(refs)
        };
        self.spawn(keeping, move |runtime, result, current| {
            let result = if current { result } else { Err(Error::Stale) };
            runtime.dosi_files_ready(&command, canvas, conversation.as_deref(), result);
        });
        Ok(())
    }

    fn dosi_files_ready(
        &mut self,
        command: &Command,
        canvas: Uuid,
        conversation: Option<&str>,
        result: Result<Vec<crate::dosi::DosiAttachment>>,
    ) {
        let Command::DosiSend {
            text,
            context,
            device,
            ..
        } = command
        else {
            return;
        };
        let sent = result.and_then(|attachments| {
            if self.dosi_chat().conversation_id() != conversation
                || self.dosi_files(device.as_deref())?.0 != canvas
            {
                return Err(Error::Stale);
            }
            let context = context
                .as_ref()
                .and_then(|context| self.dosi_context(context));
            let computer = device.as_deref().map(|device| self.dosi_computer(device));
            self.dosi.send(text, attachments, context, computer, None)
        });
        self.tend_dosi();
        match sent {
            Ok(_) => self.result(command),
            Err(error) => self.error(command, &error.before_send()),
        }
    }

    pub(super) fn dosi_command(&mut self, command: &Command) -> Result<()> {
        let fields = match command {
            Command::DosiSend {
                pictures, files, ..
            } if !pictures.is_empty() || !files.is_empty() => {
                return self.prepare_dosi_files(command);
            }
            Command::DosiSend {
                text,
                context,
                device,
                ..
            } => {
                let context = context
                    .as_ref()
                    .and_then(|context| self.dosi_context(context));
                let computer = device.as_deref().map(|device| self.dosi_computer(device));
                self.dosi.send(text, Vec::new(), context, computer, None)?;
                Value::Null
            }
            Command::DosiStop { .. } => {
                self.dosi.stop();
                Value::Null
            }
            Command::DosiUnqueue { queued_id, .. } => {
                self.dosi.unqueue(queued_id)?;
                Value::Null
            }
            Command::DosiAnswer {
                item_id, choices, ..
            } => {
                self.dosi.answer(item_id, choices.clone())?;
                Value::Null
            }
            Command::DosiNew { .. } => {
                self.dosi.renew()?;
                Value::Null
            }
            Command::DosiHistory { before, .. } => {
                json!({"page":self.dosi_chat().page(before)})
            }
            _ => self.dosi_here(command)?,
        };
        self.tend_dosi();
        self.result_with(command, fields);
        Ok(())
    }

    pub(super) fn dosi_account(&mut self, new_scope: bool) {
        let account = self.approved_account();
        self.share_dosi(account, new_scope);
        if new_scope {
            self.dosi_chat_mut().show_again();
        }
    }

    pub(super) fn dosi_computer(&self, device: &str) -> DosiComputer {
        let name = self
            .cached_events
            .get("devices.list")
            .and_then(|list| list.get("devices"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|entry| entry.get("deviceId").and_then(Value::as_str) == Some(device))
            .and_then(|entry| entry.get("label").and_then(Value::as_str))
            .unwrap_or_default();
        DosiComputer {
            device: device.to_owned(),
            name: name.to_owned(),
        }
    }

    pub(super) fn dosi_snapshot(&self) -> Value {
        json!({"type":"dosi.snapshot","dosi":self.dosi.snapshot()})
    }

    /// Lets Dosi go on, and does what follows from it: tells the apps, writes to the log, reads it.
    pub(super) fn tend_dosi(&mut self) {
        self.dosi_goes_on();
        let out = self.dosi_chat_mut().take();
        for item in &out.items {
            self.emit(json!({"type":"dosi.item","item":item.clone().shown()}));
        }
        if out.snapshot {
            self.emit(self.dosi_snapshot());
        }
        self.dosi_told_here(&out);
        let chat = self.dosi_chat();
        let (generation, Some(user)) = (chat.generation(), chat.book_user()) else {
            return;
        };
        if let Some(record) = out.write {
            let network = self.network.clone();
            let writing = async move { network.dosi_write(user, record).await };
            self.spawn(writing, move |runtime, result, _| {
                runtime.dosi_chat_mut().written(generation, result);
            });
        }
        if let Some(after) = out.read {
            let network = self.network.clone();
            let reading = async move { network.dosi_read(user, after).await };
            self.spawn(reading, move |runtime, result, _| {
                runtime.dosi.synced(generation, result);
            });
        }
        self.save_dosi_files(user, generation);
    }

    pub(super) fn watch_dosi(&mut self) {
        let Some((device, turn)) = self.dosi_chat().watched().filter(|_| self.shows_dosi()) else {
            return;
        };
        if self.dosi_watch.turn.as_deref() != Some(turn.as_str()) {
            self.dosi_watch = Watch {
                turn: Some(turn),
                ..Watch::default()
            };
        }
        let command = Command::DosiLive {
            request_id: Uuid::now_v7().to_string(),
            after: self.dosi_watch.version,
        };
        self.ask(
            |runtime, _| Some(&mut runtime.dosi_watch.question),
            &device,
            &command,
            |runtime, _, answer| runtime.dosi_watched(answer),
        );
    }

    fn dosi_watched(&mut self, answer: Result<Value>) {
        let told = answer.and_then(live_of).and_then(|(version, live)| {
            live.is_none_or(|live| self.dosi_chat_mut().live(live))
                .then_some(version)
                .ok_or_else(|| Error::Invalid("the words continue no shown text".to_owned()))
        });
        let watch = &mut self.dosi_watch;
        watch.version = told.as_ref().ok().copied();
        match told {
            Ok(_) => watch.question.answered(Duration::ZERO),
            Err(error) => {
                watch.question.failed(FIRST_RETRY, LAST_RETRY);
                tracing::debug!(%error, "another computer did not tell what its Dosi writes");
            }
        }
        self.watch_dosi();
    }

    fn shows_dosi(&self) -> bool {
        self.here.talks() || self.on_screen()
    }

    pub(super) fn dosi_due(&self) -> Option<Instant> {
        self.dosi_watch.question.due().filter(|_| {
            self.jobs.len() < MAX_JOBS && self.shows_dosi() && self.dosi_chat().watched().is_some()
        })
    }

    fn dosi_context(&self, context: &DosiContext) -> Option<String> {
        let terminal = context.terminal.as_ref().and_then(|id| {
            self.session_entries()
                .find(|entry| &entry.id == id)
                .map(|entry| {
                    format!(
                        "the session \"{}\" ({})",
                        entry.name,
                        crate::protocol::short_id(&entry.id)
                    )
                })
        });
        let project = context
            .project
            .as_ref()
            .and_then(|id| self.project_name(id))
            .map(|name| format!("the project \"{name}\""));
        match (terminal, project) {
            (Some(terminal), Some(project)) => Some(format!(
                "(In Kodosi the person has {terminal} open, in {project}.)"
            )),
            (Some(open), None) | (None, Some(open)) => {
                Some(format!("(In Kodosi the person has {open} open.)"))
            }
            (None, None) => None,
        }
    }
}

fn live_of(answer: Value) -> Result<(u64, Option<DosiLive>)> {
    match EventBody::new(answer) {
        Ok(EventBody::DosiResult {
            live_version: Some(version),
            live,
            ..
        }) => Ok((version, live)),
        Ok(EventBody::DosiError { message, .. }) => Err(Error::Text(message)),
        _ => Err(Error::Text(crate::protocol::other_version())),
    }
}
