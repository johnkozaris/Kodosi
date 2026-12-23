//! The size of a terminal and the focus of its views.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Controller {
    Local(Uuid),
    Remote(Uuid),
}

impl LocalActor {
    pub(super) async fn apply_resize(
        &mut self,
        controller: Controller,
        authorization: CancellationToken,
        wanted: ViewSize,
        claim: bool,
    ) -> Result<()> {
        if authorization.is_cancelled() {
            return Err(Error::Stale);
        }
        self.views.entry(controller, &authorization).wanted = Some(wanted);
        self.views.may_resize(controller, claim)?;
        let size = wanted.grid;
        let cell = wanted.cell.unwrap_or(self.cell);
        let changed = self.size != size || self.cell != cell;
        if changed {
            let (width, height) = cell.pty_pixels(size);
            self.pty.resize(size.rows(), size.cols(), width, height)?;
            if let Err(error) = self.follow_size(size, cell).await {
                // The program and the picture of its screen have two sizes now.
                tracing::warn!(id = %self.id, %error, "the terminal did not follow its program's size");
                self.ends = Some(text!("The terminal could not apply its new size."));
                return Err(error);
            }
        }
        self.views.take_size(controller);
        if changed {
            self.publish_size(size, cell);
        }
        Ok(())
    }

    async fn follow_size(&mut self, size: TerminalSize, cell: CellPixels) -> Result<()> {
        // Ghostty's post-reflow prompt clear misses wrapped rows, so a taller screen clears it first.
        if size.cols() != self.size.cols()
            && self.emulator.ask(SessionTerminal::cursor_at_prompt).await?
            && let Ok(taller) = TerminalSize::new(self.size.rows() + 1, self.size.cols())
        {
            self.emulator
                .ask(move |terminal| terminal.resize(taller, cell))
                .await?;
            self.publish_size(taller, cell);
        }
        let effects = self
            .emulator
            .ask(move |terminal| terminal.resize(size, cell))
            .await?;
        self.size = size;
        self.cell = cell;
        for bytes in effects {
            self.enqueue(Bytes::from(bytes), None)?;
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
        drop(self.output.send(PublishedFrame::Resize(Resize {
            rows: size.rows(),
            cols: size.cols(),
            cell,
            at_sequence: self.sequence,
        })));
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
    ) -> Result<()> {
        if authorization.is_cancelled() {
            return Err(Error::Stale);
        }
        let was_focused = self.views.focused();
        self.views.entry(controller, &authorization).focused = focused;
        if self.views.focused() != was_focused {
            self.report_focus(focused, focused.then(|| authorization.clone()))
                .await?;
        }
        if focused && acted {
            self.acted(controller, authorization).await;
        }
        Ok(())
    }

    /// The view that a person acts in brings its size.
    pub(super) async fn acted(&mut self, controller: Controller, authorization: CancellationToken) {
        if self.views.size_holder() == Some(controller) || authorization.is_cancelled() {
            return;
        }
        let Some(size) = self.views.entry(controller, &authorization).wanted else {
            self.views.take_size(controller);
            return;
        };
        let taken = self.apply_resize(controller, authorization, size, true);
        if let Err(error) = taken.await {
            tracing::debug!(id = %self.id, %error, "a focused view kept the terminal size");
        }
    }

    pub(super) async fn release(&mut self, controller: Controller) {
        let held_size = self.views.size_holder() == Some(controller);
        let Some(view) = self.views.remove(controller) else {
            return;
        };
        if view.focused
            && !self.views.focused()
            && let Err(error) = self.report_focus(false, None).await
        {
            tracing::warn!(id = %self.id, %error, "terminal view release was incomplete");
        }
        if held_size && let Some((controller, view)) = self.views.next_holder() {
            let lifetime = view.lifetime.clone();
            self.acted(controller, lifetime).await;
        }
    }
}
