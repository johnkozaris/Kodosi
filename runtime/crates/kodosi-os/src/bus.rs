use std::{sync::mpsc, thread, time::Duration};

use zbus::{Connection, connection::Builder};

const LIMIT: Duration = Duration::from_secs(3);

pub(crate) fn ask_session<T: Send + 'static>(
    question: impl AsyncFnOnce(&Connection) -> Option<T> + Send + 'static,
) -> Option<T> {
    ask(Builder::session, question)
}

pub(crate) fn ask_system<T: Send + 'static>(
    question: impl AsyncFnOnce(&Connection) -> Option<T> + Send + 'static,
) -> Option<T> {
    ask(Builder::system, question)
}

pub(crate) fn ask_on<T: Send + 'static>(
    connection: Connection,
    question: impl AsyncFnOnce(&Connection) -> Option<T> + Send + 'static,
) -> Option<T> {
    within(LIMIT, async move || question(&connection).await)
}

fn ask<T: Send + 'static>(
    bus: fn() -> Builder<'static>,
    question: impl AsyncFnOnce(&Connection) -> Option<T> + Send + 'static,
) -> Option<T> {
    within(LIMIT, async move || {
        let connection = bus().method_timeout(LIMIT).build().await.ok()?;
        question(&connection).await
    })
}

fn within<T: Send + 'static>(
    limit: Duration,
    work: impl AsyncFnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    let deadline = tokio::time::Instant::now() + limit;
    let (answer, answered) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("kodosi-bus".into())
        .spawn(move || {
            let value = zbus::block_on(async {
                tokio::time::timeout_at(deadline, work())
                    .await
                    .ok()
                    .flatten()
            });
            drop(answer.send(value));
        })
        .ok()?;
    answered.recv_timeout(limit).ok().flatten()
}
