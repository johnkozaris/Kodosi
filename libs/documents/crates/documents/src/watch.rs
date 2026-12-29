use std::{io, path::Path, sync::Arc, time::Duration};

use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::{
    sync::Notify,
    time::{Instant, Interval, MissedTickBehavior, interval_at},
};

use crate::disk::Stamp;

const POLL: Duration = Duration::from_secs(1);
const SETTLE: Duration = Duration::from_millis(40);
const REPLACE: Duration = Duration::from_millis(250);

pub(super) enum State {
    Present(Stamp),
    Waiting,
    Removed,
}

pub(super) struct Watch {
    _watcher: Option<RecommendedWatcher>,
    notice: Arc<Notify>,
    check: Interval,
    pending: bool,
    missing: bool,
}

impl Watch {
    pub(super) async fn start(path: &Path) -> Self {
        let notice = Arc::new(Notify::new());
        let wake = Arc::clone(&notice);
        let path = path.to_owned();
        let watcher = tokio::task::spawn_blocking(move || listen(&path, wake))
            .await
            .ok()
            .flatten();
        let mut check = interval_at(Instant::now() + POLL, POLL);
        check.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self {
            _watcher: watcher,
            notice,
            check,
            pending: false,
            missing: false,
        }
    }

    pub(super) async fn inspect(&mut self, path: &Path) -> State {
        match tokio::fs::metadata(path).await {
            Ok(metadata) => {
                self.missing = false;
                State::Present(Stamp::of(&metadata))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if self.missing {
                    return State::Removed;
                }
                self.missing = true;
                self.check.reset_after(REPLACE);
                self.pending = true;
                State::Waiting
            }
            Err(_) => State::Waiting,
        }
    }

    pub(super) async fn changed(&mut self) {
        loop {
            tokio::select! {
                () = self.notice.notified(), if !self.pending => {
                    self.pending = true;
                    self.check.reset_after(SETTLE);
                }
                _ = self.check.tick() => {
                    self.pending = false;
                    return;
                }
            }
        }
    }
}

fn listen(path: &Path, wake: Arc<Notify>) -> Option<RecommendedWatcher> {
    let target = path.to_owned();
    let handler = move |event: notify::Result<Event>| {
        if let Ok(event) = event
            && !event.need_rescan()
            && !event.paths.contains(&target)
        {
            return;
        }
        wake.notify_one();
    };
    let config =
        Config::default().with_event_kinds(EventKindMask::CORE | EventKindMask::ACCESS_CLOSE);
    let mut watcher = RecommendedWatcher::new(handler, config).ok()?;
    watcher
        .watch(path.parent()?, RecursiveMode::NonRecursive)
        .ok()?;
    Some(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_file_that_is_missing_while_a_program_replaces_it_is_not_removed() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("document.txt");
        let mut watch = Watch::start(&path).await;
        assert!(matches!(watch.inspect(&path).await, State::Waiting));
        std::fs::write(&path, b"new version")?;
        watch.changed().await;
        assert!(matches!(watch.inspect(&path).await, State::Present(_)));
        std::fs::remove_file(&path)?;
        assert!(matches!(watch.inspect(&path).await, State::Waiting));
        watch.changed().await;
        assert!(matches!(watch.inspect(&path).await, State::Removed));
        Ok(())
    }
}
