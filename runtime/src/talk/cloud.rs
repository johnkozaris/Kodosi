//! The ears of a talk at Soniox.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use tokio::sync::mpsc;
use tokio_util::sync::{CancellationToken, DropGuard};

use super::Message;
use crate::speech::{self, Client, Frame, Input, Recognition};

pub(super) struct Listening {
    pub input: mpsc::Sender<Input>,
    pub language: String,
    stop: Option<DropGuard>,
}

#[derive(Clone)]
pub(super) struct Mic {
    input: mpsc::Sender<Input>,
    messages: mpsc::UnboundedSender<Message>,
    stopped: Arc<AtomicBool>,
}

impl Mic {
    pub(super) fn send(&self, samples: &[f32]) {
        if self.stopped.load(Ordering::Relaxed) {
            return;
        }
        let Ok(slot) = self.input.try_reserve() else {
            if !self.stopped.swap(true, Ordering::AcqRel) && !self.input.is_closed() {
                let problem = speech::unavailable().text();
                drop(self.messages.send(Message::Failed(problem)));
            }
            return;
        };
        let mut pcm = Vec::with_capacity(samples.len() * 2);
        for sample in samples {
            pcm.extend_from_slice(&((sample.clamp(-1., 1.) * 32767.) as i16).to_le_bytes());
        }
        slot.send(Input::Audio(pcm));
    }
}

impl Listening {
    pub(super) fn stop(&mut self) {
        self.stop.take();
    }

    pub(super) fn start(
        client: Client,
        languages: Vec<String>,
        messages: &mpsc::UnboundedSender<Message>,
    ) -> (Mic, Self) {
        let (input, audio) = mpsc::channel(192);
        let mic = Mic {
            input: input.clone(),
            messages: messages.clone(),
            stopped: Arc::default(),
        };
        let cancel = CancellationToken::new();
        let language = speech::hints(&languages)
            .first()
            .cloned()
            .unwrap_or_else(|| "en".to_owned());
        let listening = Self {
            input,
            language,
            stop: Some(cancel.clone().drop_guard()),
        };
        let sender = messages.clone();
        tokio::spawn(async move {
            let stream = speech::listen(
                client,
                Recognition::Talk,
                languages,
                audio,
                &cancel,
                |heard| {
                    if let Frame::Words {
                        text,
                        language,
                        settled,
                        start,
                        end,
                    } = heard
                    {
                        sender
                            .send(Message::Soniox {
                                text,
                                language,
                                settled,
                                from: start,
                                to: end,
                            })
                            .map_err(|_| crate::Error::Stopped)?;
                    }
                    Ok(())
                },
            );
            if let Err(error) = stream.await
                && !cancel.is_cancelled()
            {
                drop(sender.send(Message::Failed(error.text())));
            }
        });
        (mic, listening)
    }
}
