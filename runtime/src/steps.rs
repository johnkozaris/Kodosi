//! How the tasks of the runtime work together.
//!
//! A task owns its state alone. Others hand it steps, which run one at a time in the order they
//! arrive. Work that takes time runs beside the task and comes back to it as a step, so what
//! follows from the work stands where the work starts.

use tokio::task::JoinSet;

/// What a task does with its own state.
pub(crate) type Step<T> = Box<dyn FnOnce(&mut T) + Send>;

/// The work that runs beside a task. Dropping it ends the work.
pub(crate) struct Jobs<T: 'static>(JoinSet<Step<T>>);

impl<T: 'static> Default for Jobs<T> {
    fn default() -> Self {
        Self(JoinSet::new())
    }
}

impl<T: 'static> Jobs<T> {
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// Runs `work`, and then `after` with what came of it.
    pub(crate) fn start<R: Send + 'static>(
        &mut self,
        work: impl Future<Output = R> + Send + 'static,
        after: impl FnOnce(&mut T, R) + Send + 'static,
    ) {
        self.0.spawn(async move {
            let result = work.await;
            Box::new(move |task: &mut T| after(task, result)) as Step<T>
        });
    }

    /// What follows from the work that ends next. Waits for ever while there is none.
    pub(crate) async fn next(&mut self) -> Step<T> {
        loop {
            match self.0.join_next().await {
                Some(Ok(step)) => return step,
                Some(Err(error)) => tracing::error!(%error, "work beside a task failed"),
                None => std::future::pending().await,
            }
        }
    }

    pub(crate) async fn shutdown(&mut self) {
        self.0.shutdown().await;
    }
}
