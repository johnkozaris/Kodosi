//! The size of a terminal and the focus of its views.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Controller {
    Local(Uuid),
    Remote(Uuid),
}

pub(super) enum ResizeError {
    Rejected(Error),
    Diverged(Error),
}

impl ResizeError {
    pub(super) fn split(self) -> (Error, bool) {
        match self {
            Self::Rejected(error) => (error, false),
            Self::Diverged(error) => (error, true),
        }
    }
}

pub(super) fn size_not_applied() -> Text {
    text!("The terminal could not apply its new size.")
}

impl LocalActor {
    pub(super) async fn apply_resize(
        &mut self,
        controller: Controller,
        authorization: CancellationToken,
        wanted: ViewSize,
        claim: bool,
    ) -> std::result::Result<(), ResizeError> {
        if authorization.is_cancelled() {
            return Err(ResizeError::Rejected(Error::Stale));
        }
        self.views.entry(controller, &authorization).wanted = Some(wanted);
        self.views
            .may_resize(controller, claim)
            .map_err(ResizeError::Rejected)?;
        let size = wanted.grid;
        let cell = wanted.cell.unwrap_or(self.cell);
        let changed = self.size != size || self.cell != cell;
        if changed {
            let (width, height) = cell.pty_pixels(size);
            self.resize_grid(size, cell, width, height).await?;
        }
        self.views.take_size(controller);
        if changed {
            self.publish_size(size, cell);
        }
        Ok(())
    }

    async fn resize_grid(
        &mut self,
        size: TerminalSize,
        cell: CellPixels,
        width: Option<u16>,
        height: Option<u16>,
    ) -> std::result::Result<(), ResizeError> {
        self.pty
            .resize(size.rows(), size.cols(), width, height)
            .map_err(Error::from)
            .map_err(ResizeError::Rejected)?;
        // Ghostty's post-reflow prompt clear misses wrapped rows, so a taller screen clears it first.
        if size.cols() != self.size.cols()
            && self
                .emulator
                .ask(SessionTerminal::cursor_at_prompt)
                .await
                .map_err(ResizeError::Diverged)?
            && let Ok(taller) = TerminalSize::new(self.size.rows() + 1, self.size.cols())
        {
            self.emulator
                .ask(move |terminal| terminal.resize(taller, cell))
                .await
                .map_err(ResizeError::Diverged)?;
            self.publish_size(taller, cell);
        }
        let effects = self
            .emulator
            .ask(move |terminal| terminal.resize(size, cell))
            .await
            .map_err(ResizeError::Diverged)?;
        self.size = size;
        self.cell = cell;
        for bytes in effects {
            self.enqueue(Bytes::from(bytes), None)
                .map_err(ResizeError::Diverged)?;
        }
        Ok(())
    }

    fn publish_size(&mut self, size: TerminalSize, cell: CellPixels) {
        self.subscribers.control(&ControlFrame::Resize {
            rows: size.rows(),
            cols: size.cols(),
            cell,
            at_sequence: self.sequence,
        });
        drop(self.output.send(PublishedFrame::Resize {
            rows: size.rows(),
            cols: size.cols(),
            cell,
            at_sequence: self.sequence,
        }));
    }

    async fn report_focus(
        &mut self,
        focused: bool,
        authorization: Option<CancellationToken>,
    ) -> Result<()> {
        let bytes = self
            .emulator
            .ask(move |terminal| terminal.focus(focused))
            .await?;
        self.enqueue(Bytes::from(bytes), authorization)
    }

    pub(super) async fn focus_view(
        &mut self,
        controller: Controller,
        authorization: CancellationToken,
        focused: bool,
        acted: bool,
    ) -> (Result<()>, bool) {
        if authorization.is_cancelled() {
            return (Err(Error::Stale), false);
        }
        let was_focused = self.views.focused();
        self.views.entry(controller, &authorization).focused = focused;
        if self.views.focused() != was_focused
            && let Err(error) = self
                .report_focus(focused, focused.then(|| authorization.clone()))
                .await
        {
            return (Err(error), false);
        }
        if !focused || !acted {
            return (Ok(()), false);
        }
        match self.acted(controller, authorization).await {
            Ok(()) => (Ok(()), false),
            Err(error) => (Err(error), true),
        }
    }

    pub(super) async fn acted(
        &mut self,
        controller: Controller,
        authorization: CancellationToken,
    ) -> Result<()> {
        if self.views.size_holder() == Some(controller) || authorization.is_cancelled() {
            return Ok(());
        }
        let Some(size) = self.views.entry(controller, &authorization).wanted else {
            self.views.take_size(controller);
            return Ok(());
        };
        match self
            .apply_resize(controller, authorization, size, true)
            .await
        {
            Ok(()) => Ok(()),
            Err(ResizeError::Rejected(error)) => {
                tracing::debug!(id = %self.id, %error, "a focused view kept the terminal size");
                Ok(())
            }
            Err(ResizeError::Diverged(error)) => Err(error),
        }
    }

    async fn give_size_back(&mut self) -> Option<Text> {
        let (controller, view) = self.views.next_holder()?;
        let authorization = view.lifetime.clone();
        let error = self.acted(controller, authorization).await.err()?;
        tracing::warn!(id = %self.id, %error, "the terminal could not give the size back");
        Some(size_not_applied())
    }

    pub(super) async fn release(&mut self, controller: Controller) -> Option<Text> {
        let held_size = self.views.size_holder() == Some(controller);
        let view = self.views.remove(controller)?;
        if view.focused
            && !self.views.focused()
            && let Err(error) = self.report_focus(false, None).await
        {
            tracing::warn!(id = %self.id, %error, "terminal view release was incomplete");
        }
        if held_size {
            return self.give_size_back().await;
        }
        None
    }

    pub(super) async fn local_resize(
        &mut self,
        connection: Uuid,
        size: ViewSize,
        claim: bool,
        reply: Reply<()>,
    ) -> Option<Text> {
        if reply.is_closed() {
            return None;
        }
        let result = match self.subscribers.authorization(connection) {
            Ok(authorization) => {
                self.apply_resize(Controller::Local(connection), authorization, size, claim)
                    .await
            }
            Err(error) => Err(ResizeError::Rejected(error)),
        };
        let (result, fatal) = match result {
            Ok(()) => (Ok(()), false),
            Err(error) => {
                let (error, fatal) = error.split();
                (Err(error), fatal)
            }
        };
        drop(reply.send(result));
        fatal.then(size_not_applied)
    }
}
