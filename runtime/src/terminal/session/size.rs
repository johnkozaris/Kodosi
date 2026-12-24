//! The size of a terminal and the focus of its views.

use bytes::Bytes;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::LocalActor;
use crate::{Error, Result, terminal::ViewSize};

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
        self.controllers.entry(controller, &authorization).wanted = Some(wanted);
        self.controllers.may_resize(controller, claim)?;
        let before = self.screen.size();
        let (size, cell) = (wanted.grid, wanted.cell.unwrap_or(before.1));
        if (size, cell) != before {
            let (width, height) = cell.pty_pixels(size);
            self.pty.resize(size.rows(), size.cols(), width, height)?;
            match self.screen.resize(size, cell).await {
                Ok(answers) => {
                    for answer in answers {
                        self.typing.reply(answer);
                    }
                }
                Err(error) => {
                    // The program and the picture of its screen have two sizes now.
                    tracing::warn!(id = %self.id, %error, "the terminal did not follow its program's size");
                    self.ending.reason = Some(text!("The terminal could not apply its new size."));
                    return Err(error);
                }
            }
        }
        self.controllers.take_size(controller);
        Ok(())
    }

    async fn report_focus(
        &mut self,
        focused: bool,
        authorization: Option<CancellationToken>,
    ) -> Result<()> {
        let bytes = self
            .screen
            .ask(move |terminal| terminal.focus(focused))
            .await?;
        self.typing.add(Bytes::from(bytes), authorization)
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
        let was_focused = self.controllers.focused();
        self.controllers.entry(controller, &authorization).focused = focused;
        if self.controllers.focused() != was_focused {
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
        if self.controllers.size_holder() == Some(controller) || authorization.is_cancelled() {
            return;
        }
        let Some(size) = self.controllers.entry(controller, &authorization).wanted else {
            self.controllers.take_size(controller);
            return;
        };
        let taken = self.apply_resize(controller, authorization, size, true);
        if let Err(error) = taken.await {
            tracing::debug!(id = %self.id, %error, "a focused view kept the terminal size");
        }
    }

    pub(super) async fn release(&mut self, controller: Controller) {
        let held_size = self.controllers.size_holder() == Some(controller);
        let Some(view) = self.controllers.remove(controller) else {
            return;
        };
        if view.focused
            && !self.controllers.focused()
            && let Err(error) = self.report_focus(false, None).await
        {
            tracing::warn!(id = %self.id, %error, "terminal view release was incomplete");
        }
        if held_size && let Some((controller, view)) = self.controllers.next_holder() {
            let lifetime = view.lifetime.clone();
            self.acted(controller, lifetime).await;
        }
    }
}
