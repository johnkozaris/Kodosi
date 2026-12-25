//! The way of a phone's app to its runtime, which runs in the same process.

use std::sync::Arc;

use bytes::Bytes;
use kodosi_runtime::{
    CommandEnvelope, Config, Direct, Error, Event, RuntimeHandle, terminal, text,
};
use tokio::sync::broadcast;
use uuid::Uuid;

use super::{
    KODOSI_FFI_OK, KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED,
    callbacks::{State, lock},
    instance::{Done, Instance, code},
    pending::Pending,
    video,
    views::View,
};

pub(super) struct Link {
    runtime: RuntimeHandle,
    pending: Arc<Pending>,
}

pub(super) struct Runner {
    initial: Vec<Event>,
    events: broadcast::Receiver<Event>,
}

pub(super) struct Connected {
    session: Uuid,
    incarnation: Uuid,
    connection: Uuid,
}

impl Link {
    pub(super) async fn open(config: &Config) -> Result<(Self, Runner), Error> {
        let link = Self {
            pending: Arc::default(),
            runtime: kodosi_runtime::start(config.clone()).await?,
        };
        let (initial, events) = link.runtime.observe().await?;
        Ok((link, Runner { initial, events }))
    }

    pub(super) const fn talk_line(&self) -> &Arc<kodosi_runtime::TalkLine> {
        self.runtime.talk_line()
    }

    pub(super) fn talk(&self, input: kodosi_runtime::TalkInput) -> Done {
        self.runtime.talk(input).map_err(|error| code(&error))
    }

    pub(super) fn command(&self, envelope: CommandEnvelope) -> Done {
        self.pending.submit(envelope, |envelope| {
            self.runtime
                .try_send(envelope)
                .map_err(|error| code(&error))
        })
    }

    pub(super) fn frame(&self, pipe: Uuid, frame: Bytes) -> Done {
        let sent = self.runtime.try_send_frame(pipe, frame);
        sent.map_err(|error| code(&error))
    }

    pub(super) fn connect_terminal(
        &self,
        instance: &Instance,
        session: Uuid,
        view: Arc<View>,
    ) -> Done {
        let runtime = self.runtime.clone();
        let state = Arc::clone(&instance.state);
        instance.spawn(async move {
            connect_terminal(&runtime, &state, session, &view).await;
            state.ended(&view);
        })
    }

    pub(super) fn watch_video(
        &self,
        instance: &Instance,
        pipe: Uuid,
        watch: Arc<video::Watch>,
    ) -> Done {
        let runtime = self.runtime.clone();
        let state = Arc::clone(&instance.state);
        instance.spawn(async move {
            let watched = tokio::select! {
                biased;
                () = watch.cancel.cancelled() => return,
                watched = runtime.watch_video(pipe) => watched,
            };
            match watched {
                Ok(watched) => {
                    video::serve(state, Arc::clone(&watch), watched.shown, watched.took).await;
                }
                Err(error) => tracing::info!(%pipe, %error, "the app could not watch a video"),
            }
            watch.retire();
        })
    }

    pub(super) async fn stopped(&self) {
        self.runtime.stopped().await;
    }

    pub(super) async fn shutdown(&self) {
        self.runtime.shutdown().await;
    }
}

impl Connected {
    pub(super) fn control(
        &self,
        instance: &Instance,
        view: &Arc<View>,
        envelope: CommandEnvelope,
    ) -> Done {
        let reply = instance
            .link
            .runtime
            .terminal_control(envelope, self.connection);
        let state = Arc::clone(&instance.state);
        let view = Arc::clone(view);
        instance.spawn(async move {
            match reply.await {
                Ok(Some(answer)) => state.control(&view, answer),
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "terminal control was not applied"),
            }
        })
    }

    pub(super) fn input(&self, instance: &Instance, bytes: &[u8]) -> Done {
        instance
            .link
            .runtime
            .input(
                self.session,
                self.incarnation,
                self.connection,
                Bytes::copy_from_slice(bytes),
            )
            .map_err(|error| code(&error))
    }
}

impl Runner {
    pub(super) fn spawn(self, instance: &Instance) -> Done {
        let runtime = instance.link.runtime.clone();
        let state = Arc::clone(&instance.state);
        let Self {
            initial,
            mut events,
        } = self;
        let pending = Arc::clone(&instance.link.pending);
        pending.monitor(instance)?;
        instance.spawn(async move {
            let deliver = |event: &Event| {
                if let Ok(value) = serde_json::to_value(event) {
                    pending.deliver(&state, value);
                }
            };
            let Ok(mut direct) = runtime.direct().await else {
                return;
            };
            for event in &initial {
                deliver(event);
            }
            loop {
                state.events.room().await;
                tokio::select! {
                    () = state.cancel.cancelled() => break,
                    event = events.recv() => match event {
                        Ok(event) if event.reaches(runtime.client()) => deliver(&event),
                        Ok(_) => {}
                        Err(broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::warn!(skipped, "the app fell behind the runtime's events, so it starts again from a snapshot");
                            match runtime.observe().await {
                                Ok((snapshot, receiver)) => {
                                    events = receiver;
                                    for event in &snapshot { deliver(event); }
                                }
                                Err(_) => break,
                            }
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    },
                    direct = direct.recv() => match direct {
                        Some(Direct::Event(event)) => deliver(&event),
                        Some(Direct::Frame(pipe, frame)) => state.tell(Some(pipe), frame),
                        None => break,
                    },
                }
            }
        })
    }
}

async fn connect_terminal(runtime: &RuntimeHandle, state: &State, session: Uuid, view: &View) {
    let subscribed = tokio::select! {
        biased;
        () = view.cancel.cancelled() => return,
        subscribed = runtime.subscribe_terminal(session) => subscribed,
    };
    let subscription = match subscribed {
        Ok(subscription) => subscription,
        Err(error) => {
            state.result(view, code(&error));
            return;
        }
    };
    if !state.checkpoint(view, &subscription.checkpoint) {
        state.result(view, KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED);
        return;
    }
    *lock(&view.connected) = Some(Connected {
        session,
        incarnation: subscription.incarnation_id,
        connection: subscription.connection_id,
    });
    state.result(view, KODOSI_FFI_OK);
    stream_terminal(state, view, subscription).await;
}

async fn stream_terminal(state: &State, view: &View, mut subscription: terminal::Subscription) {
    use terminal::{ControlFrame, Frame};
    let reason = loop {
        tokio::select! {
            biased;
            () = view.cancel.cancelled() => return,
            () = view.refresh.notified() => subscription.start_over(),
            frame = subscription.recv() => match frame {
                Ok(Some(Frame::Data(output))) => state.data(view, &output.bytes),
                Ok(Some(Frame::Control(ControlFrame::Resize(resize)))) => state.resized(view, resize),
                Ok(Some(Frame::Control(ControlFrame::Snapshot { checkpoint, .. }))) => {
                    if !state.checkpoint(view, &checkpoint) {
                        break text::Text::plain("the terminal snapshot could not be restored");
                    }
                }
                Ok(Some(Frame::Control(ControlFrame::Closed { reason, .. }))) => break reason,
                Ok(None) => break text!("The connection to the session ended."),
                Err(error) => break error.text(),
            }
        }
    };
    state.closed(view, &reason);
}
