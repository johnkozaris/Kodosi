//! The screen of a session here. Its views here and on other devices get output and sizes in one
//! order, and every snapshot says where in that order it stands.

use std::time::Duration;

use bytes::Bytes;
use tokio::{sync::broadcast, time::Instant};
use uuid::Uuid;

use crate::{
    Error, Result,
    network::{CheckpointCut, PublishedFrame},
    terminal::{
        CellPixels, Checkpoint, ControlFrame, DataFrame, Resize, Subscription, TerminalSize,
        emulator::{SessionTerminal, SessionTerminalHandle, TerminalEffect},
        subscribers::Subscribers,
    },
    text::Text,
};

const REFRESH_AGAIN: Duration = Duration::from_secs(1);
const PROMPT_QUIET: Duration = Duration::from_millis(300);
const SAVE_CURSOR: &[u8] = b"\x1b7";

pub(super) struct Screen {
    incarnation: Uuid,
    emulator: SessionTerminalHandle,
    size: TerminalSize,
    cell: CellPixels,
    /// The place of the next output in the order.
    sequence: u64,
    /// The output up to here was there when somebody read the screen for news.
    seen: u64,
    /// The views on this device.
    views: Subscribers,
    /// Reaches the views on other devices.
    output: broadcast::Sender<PublishedFrame>,
    output_at: Option<Instant>,
    next_refresh: Instant,
}

impl Screen {
    pub(super) fn new(
        incarnation: Uuid,
        emulator: SessionTerminalHandle,
        (size, cell): (TerminalSize, CellPixels),
        output: broadcast::Sender<PublishedFrame>,
    ) -> Self {
        Self {
            incarnation,
            emulator,
            size,
            cell,
            sequence: 0,
            seen: 0,
            views: Subscribers::default(),
            output,
            output_at: None,
            next_refresh: Instant::now(),
        }
    }

    pub(super) async fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut SessionTerminal) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.emulator.ask(job).await
    }

    pub(super) const fn size(&self) -> (TerminalSize, CellPixels) {
        (self.size, self.cell)
    }

    /// The views on this device, to ask them. Only the screen changes them.
    pub(super) const fn views(&self) -> &Subscribers {
        &self.views
    }

    /// Whether the program wrote something since this was asked last.
    pub(super) fn has_news(&mut self) -> bool {
        std::mem::replace(&mut self.seen, self.sequence) != self.sequence
    }

    /// Whether the program wrote something, and nothing more for a moment.
    pub(super) fn is_quiet(&self) -> bool {
        self.output_at
            .is_some_and(|output| output.elapsed() >= PROMPT_QUIET)
    }

    /// Shows what the program wrote, and returns what the program wants with it.
    pub(super) async fn show(&mut self, bytes: Bytes) -> Result<Vec<TerminalEffect>> {
        self.output_at = Some(Instant::now());
        let shown = bytes.clone();
        let effects = self
            .ask(move |terminal| terminal.process_output(&shown))
            .await?;
        self.views.data(&DataFrame {
            sequence: self.sequence,
            bytes: bytes.clone(),
        });
        self.publish(PublishedFrame::Raw {
            sequence: self.sequence,
            bytes,
        });
        self.sequence += 1;
        Ok(effects)
    }

    /// Takes the size that the program has by now, and returns what the program hears of it.
    pub(super) async fn resize(
        &mut self,
        size: TerminalSize,
        cell: CellPixels,
    ) -> Result<Vec<Vec<u8>>> {
        if self.ask(SessionTerminal::cursor_at_prompt).await? {
            // Ghostty keeps the row of the saved cursor on the screen. One that a full-screen program
            // left far below would push the lines above it out of a smaller screen.
            self.show(Bytes::from_static(SAVE_CURSOR)).await?;
            // Ghostty's post-reflow prompt clear misses wrapped rows, so a taller screen clears it first.
            if size.cols() != self.size.cols()
                && let Ok(taller) = TerminalSize::new(self.size.rows() + 1, self.size.cols())
            {
                self.take_size(taller, cell).await?;
            }
        }
        self.take_size(size, cell).await
    }

    async fn take_size(&mut self, size: TerminalSize, cell: CellPixels) -> Result<Vec<Vec<u8>>> {
        let answers = self
            .ask(move |terminal| terminal.resize(size, cell))
            .await?;
        self.size = size;
        self.cell = cell;
        let resize = Resize {
            rows: size.rows(),
            cols: size.cols(),
            cell,
            at_sequence: self.sequence,
        };
        self.views.control(&ControlFrame::Resize(resize));
        self.publish(PublishedFrame::Resize(resize));
        Ok(answers)
    }

    /// Sends something to the other devices in the order of the output.
    pub(super) fn publish(&self, frame: PublishedFrame) {
        drop(self.output.send(frame));
    }

    async fn checkpoint(&self) -> Result<Checkpoint> {
        self.ask(|terminal| terminal.checkpoint(true, u64::MAX))
            .await
    }

    pub(super) async fn subscribe(&mut self) -> Result<Subscription> {
        let checkpoint = self.checkpoint().await?;
        self.views
            .subscribe(self.incarnation, checkpoint, self.sequence)
    }

    /// Lets go of the views that left, and gives the whole screen to the views here that missed
    /// output and read what they have.
    pub(super) async fn refresh(&mut self) -> Result<()> {
        self.views.prune();
        if self.views.caught_up() && Instant::now() >= self.next_refresh {
            let checkpoint = self.checkpoint().await.inspect_err(|_| {
                self.next_refresh = Instant::now() + REFRESH_AGAIN;
            })?;
            self.views.refresh(&checkpoint, self.sequence);
        }
        Ok(())
    }

    /// The screen for a view on another device. Its mark stands at the same place in the output.
    pub(super) async fn cut(
        &self,
        request_id: Uuid,
        history: bool,
        image_data_bytes: u64,
    ) -> Result<CheckpointCut> {
        let checkpoint = self
            .ask(move |terminal| terminal.checkpoint(history, image_data_bytes))
            .await?;
        self.output
            .send(PublishedFrame::BootstrapBarrier { request_id })
            .map_err(|_| Error::Other("Terminal publication disconnected.".to_owned()))?;
        Ok(CheckpointCut {
            checkpoint,
            next_sequence: self.sequence,
        })
    }

    pub(super) fn close(&mut self, reason: Text) {
        self.views.close(&reason, self.sequence);
        self.publish(PublishedFrame::Closed {
            reason,
            final_sequence: self.sequence,
        });
    }
}
