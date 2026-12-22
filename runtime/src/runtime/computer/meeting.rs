use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Runtime, local::Local, target::type_with};
use crate::{
    Command, Error, Result,
    canvas::{CanvasHandle, Show},
    dosi::Output,
    protocol::{ListenSide, ListenWord, MeetingReport, MeetingTarget, parse_id},
};

mod transcript;
use transcript::{Ended, Listening};

pub(in crate::runtime) struct Active {
    app: Uuid,
    target: Option<MeetingTarget>,
    canvas: CanvasHandle,
    shown: tokio::task::JoinHandle<()>,
    listening: Listening,
    incomplete: bool,
}

fn now() -> i64 {
    i64::try_from(crate::identity::now_ms()).unwrap_or(i64::MAX)
}

fn save_error(error: std::io::Error) -> Error {
    Error::Text(text!(
        "Could not save the entire transcript. {error}",
        error = error.to_string()
    ))
}

impl Runtime {
    fn meeting_session(&self, target: &MeetingTarget) -> Result<&Local> {
        self.here
            .local
            .get(&parse_id(&target.session_id)?)
            .filter(|local| {
                local.comes_back()
                    && local.entry.incarnation_id == target.incarnation_id
                    && local.entry.program.as_deref() == Some(target.agent.name())
            })
            .ok_or(Error::Stale)
    }

    pub(in crate::runtime) fn meeting_command(
        &mut self,
        command: &Command,
        consumer: Uuid,
        lifetime: CancellationToken,
    ) -> Result<()> {
        match command {
            Command::MeetingControl {
                request_id,
                target,
                action,
            } => {
                if !cfg!(target_os = "macos") {
                    return Err(Error::Invalid("Record meetings in the Mac app.".into()));
                }
                if let Some(target) = target {
                    self.meeting_session(target)?;
                }
                let app = self
                    .here
                    .meeting
                    .as_ref()
                    .map(|meeting| meeting.app)
                    .or_else(|| self.apps().next())
                    .ok_or_else(|| Error::Invalid("Open Kodosi on this Mac first.".into()))?;
                self.answers()
                    .get_mut(request_id)
                    .ok_or(Error::Stale)?
                    .recorder = Some(app);
                self.tell(app, json!({"type":"meeting.request","ticket":request_id,"target":target,"action":action}));
                return Ok(());
            }
            Command::MeetingReply { ticket, report, .. } => {
                if self
                    .answers()
                    .get(ticket)
                    .and_then(|answer| answer.recorder)
                    != Some(consumer)
                {
                    return Err(Error::Stale);
                }
                self.meeting_reply(ticket, report);
            }
            Command::MeetingStart {
                target,
                source,
                utc_offset_minutes,
                notes,
                room,
                ..
            } => {
                if self.here.meeting.is_some() {
                    return Err(Error::Busy);
                }
                let (folder, canvas, session) = if let Some(target) = target {
                    let local = self.meeting_session(target)?;
                    (
                        self.here.config.data_root.clone(),
                        local.terminal.canvas.clone(),
                        local.entry.name.clone(),
                    )
                } else {
                    let folder = self.dosi.meeting_folder()?;
                    self.keep_dosi_canvas();
                    let canvas = self.here.dosi_canvas.as_ref().ok_or(Error::NotFound)?;
                    (
                        folder,
                        canvas.place.canvas.clone(),
                        canvas.entry.name.clone(),
                    )
                };
                let listening = Listening::start(
                    &folder,
                    source,
                    now(),
                    *utc_offset_minutes,
                    *notes,
                    *room,
                    lifetime,
                )?;
                let mut answer = super::events::answer(command, Ok(()));
                answer["meeting"] = json!(listening.state());
                let show = Show {
                    paths: vec![listening.path().to_owned()],
                    address: None,
                    browser_as_it_is: false,
                    screen: None,
                    folder,
                    session,
                    agent: None,
                };
                if target.is_none() {
                    self.dosi.transcript = Some(listening.name().to_owned());
                }
                let show_canvas = canvas.clone();
                let shown = tokio::spawn(async move {
                    if let Err(error) = show_canvas.show(show).await {
                        tracing::warn!(%error, "the canvas did not show the meeting transcript");
                    }
                });
                self.here.meeting = Some(Active {
                    app: consumer,
                    target: target.clone(),
                    canvas,
                    shown,
                    listening,
                    incomplete: false,
                });
                self.meeting_changed(target.is_none());
                self.emit(answer);
                return Ok(());
            }
            Command::MeetingHeard {
                call,
                side,
                words,
                until,
                ..
            } => {
                self.hear_meeting(consumer, call, *side, words.clone(), *until)?;
            }
            Command::MeetingStop {
                call, incomplete, ..
            } => {
                if self
                    .here
                    .meeting
                    .as_ref()
                    .is_some_and(|active| active.app == consumer && active.listening.is(call))
                {
                    if *incomplete {
                        self.meeting_incomplete(call);
                    }
                    self.stop_meeting(true)?;
                }
            }
            _ => return Err(Error::Invalid("Expected a meeting command.".into())),
        }
        self.result(command);
        Ok(())
    }

    pub(in crate::runtime) fn is_meeting_app(&self, app: Uuid, call: &str) -> bool {
        self.here
            .meeting
            .as_ref()
            .is_some_and(|active| active.app == app && active.listening.is(call))
    }

    pub(in crate::runtime) fn meeting_incomplete(&mut self, call: &str) {
        if let Some(active) = self.here.meeting.as_mut().filter(|a| a.listening.is(call)) {
            active.incomplete = true;
        }
    }

    pub(in crate::runtime) fn hear_meeting(
        &mut self,
        app: Uuid,
        call: &str,
        side: ListenSide,
        words: Vec<ListenWord>,
        until: u32,
    ) -> Result<()> {
        if let Some(active) = self
            .here
            .meeting
            .as_mut()
            .filter(|a| a.app == app && a.listening.is(call))
        {
            let saved = active.listening.hear(side, words, until);
            if active.listening.is_over(now()) {
                self.finish_meeting(true);
            }
            saved.map_err(save_error)?;
        }
        Ok(())
    }

    fn meeting_reply(&self, ticket: &str, report: &MeetingReport) {
        let event = match report {
            MeetingReport::Failed { message } => {
                json!({"type":"meeting.error","operation":"meeting.control","requestId":ticket,"message":message})
            }
            _ => {
                json!({"type":"meeting.result","operation":"meeting.control","requestId":ticket,"report":report})
            }
        };
        self.emit(event);
    }

    pub(super) fn meeting_state(&self) -> Value {
        json!({"type":"meeting.state","call":self.here.meeting.as_ref().map(|active|active.listening.id())})
    }

    fn meeting_changed(&mut self, dosi: bool) {
        self.emit(self.meeting_state());
        self.dosi_output(Output {
            snapshot: dosi,
            ..Output::default()
        });
    }

    pub(super) fn fail_meeting_requests(&self, only_missing_apps: bool, message: &str) {
        let lost: Vec<_> = self
            .answers()
            .iter()
            .filter(|(_, answer)| {
                answer
                    .recorder
                    .is_some_and(|app| !only_missing_apps || !self.consumers.contains_key(&app))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for ticket in lost {
            self.meeting_reply(
                &ticket,
                &MeetingReport::Failed {
                    message: message.to_owned(),
                },
            );
        }
    }

    pub(in crate::runtime) fn meeting_app_left(&mut self) {
        if self
            .here
            .meeting
            .as_ref()
            .is_some_and(|active| active.listening.has_lost_its_app())
        {
            self.finish_meeting(true);
        }
        self.fail_meeting_requests(true, "The recording app closed.");
    }

    pub(super) fn check_meeting_target(&mut self) {
        if let Some(active) = &self.here.meeting {
            let gone = match &active.target {
                Some(target) => self.meeting_session(target).is_err(),
                None => self.dosi.transcript.is_none(),
            };
            if gone {
                self.finish_meeting(false);
            }
        }
    }

    pub(super) fn stop_meeting_speech(&mut self, call: &str) -> bool {
        let stopped: Vec<_> = self
            .speech
            .streams
            .extract_if(|_, s| s.meeting.as_ref().is_some_and(|(id, _)| id == call))
            .collect();
        let interrupted = !stopped.is_empty();
        for (stream, owner) in stopped {
            self.speech_closed(&owner, stream, None);
        }
        interrupted
    }

    pub(super) fn finish_meeting(&mut self, ask: bool) {
        if let Err(error) = self.stop_meeting(ask) {
            if let Some(active) = &self.here.meeting {
                if let Err(error) = active.listening.recover_tail() {
                    tracing::warn!(%error, "could not recover the end of the meeting");
                }
                self.tell(
                    active.app,
                    json!({"type":"meeting.notice","message":error.text()}),
                );
            }
            self.close_meeting(false);
        }
    }

    fn stop_meeting(&mut self, ask: bool) -> Result<()> {
        let Some(active) = &mut self.here.meeting else {
            return Ok(());
        };
        if let Err(error) = active.listening.finish() {
            if !active.listening.displaced() {
                return Err(save_error(error));
            }
            let app = active.app;
            if let Some(path) = active.listening.recover_tail().map_err(save_error)? {
                let message = text!(
                    "The meeting transcript changed during recording. Unsaved words are in {file}.",
                    file = path.to_string_lossy().into_owned()
                );
                self.tell(app, json!({"type":"meeting.notice","message":message}));
            }
            self.close_meeting(false);
        } else {
            self.close_meeting(ask);
        }
        Ok(())
    }

    fn close_meeting(&mut self, ask: bool) {
        let Some(Active {
            app,
            target,
            canvas,
            shown,
            listening,
            incomplete,
        }) = self.here.meeting.take()
        else {
            return;
        };
        let interrupted = self.stop_meeting_speech(&listening.id().to_string());
        let ask = ask && !incomplete && !interrupted;
        let file = listening.path().to_string_lossy().into_owned();
        self.dosi.transcript = None;
        self.meeting_changed(target.is_none());
        match listening.close() {
            Ended::Empty(path) => {
                if target.is_none() {
                    self.here.dosi_shown.forget(&path);
                }
                tokio::spawn(async move {
                    drop(shown.await);
                    drop(canvas.take_off(&path).await);
                });
            }
            Ended::Transcript { name, notes } if ask && notes => {
                let file = if target.is_some() { file } else { name };
                let request = text!(
                    "Write meeting notes from “{file}” using `kodosi skill meeting`.",
                    file = file
                )
                .in_language(crate::text::language());
                let asked = self.ask_for_notes(app, target.as_ref(), request);
                self.notes_asked(app, asked);
            }
            Ended::Transcript { .. } => {}
        }
    }

    fn ask_for_notes(
        &mut self,
        app: Uuid,
        target: Option<&MeetingTarget>,
        request: String,
    ) -> Result<()> {
        let Some(target) = target else {
            let mut out = Output::default();
            self.dosi
                .send(&request, Vec::new(), None, None, None, &mut out)?;
            self.dosi_output(out);
            return Ok(());
        };
        self.job_capacity()?;
        let local = self.meeting_session(target)?;
        if local.entry.face.is_some() {
            let chat = local.terminal.chat.clone();
            let agent = target.agent;
            let asking = async move { chat.prompt(agent, request).await };
            self.spawn_for_person(asking, move |runtime, result| {
                runtime.notes_asked(app, result);
            });
        } else {
            let terminal = local.terminal.clone();
            let agent = target.agent;
            let delivery = type_with(request, true, move |text, delivery| {
                terminal.prompt(text.into(), agent, delivery)
            });
            self.spawn_for_person(delivery, move |runtime, result| {
                runtime.notes_asked(app, result);
            });
        }
        Ok(())
    }

    fn notes_asked(&self, app: Uuid, result: Result<()>) {
        if let Err(error) = result {
            self.tell(app, json!({"type":"meeting.notice","message":error.text()}));
        }
    }
}
