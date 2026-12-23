use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use screen::{Notice, Screens, Settings};
use tokio::sync::watch;

use crate::canvas::pipe::Viewed;

pub(super) fn screens(
    data_root: &Path,
    owner: watch::Receiver<Option<String>>,
    stopped: impl Fn() + Send + Sync + 'static,
) -> Option<Screens> {
    let helper = std::env::var_os("KODOSI_SCREEN_HELPER")
        .map(PathBuf::from)
        .or_else(beside_the_host)
        .filter(|helper| helper.is_file())?;
    let arguments = if cfg!(target_os = "linux") {
        vec!["--grant".into(), data_root.join("screen-grant.json").into()]
    } else {
        Vec::new()
    };
    Some(Screens::new(Settings {
        helper,
        arguments,
        notice: Arc::new(|devices| {
            let language = crate::text::language();
            let watching = match devices {
                [device] => text!("{device} is watching", device = device),
                _ => text!("{devices} are watching", devices = devices.join(", ")),
            };
            Notice {
                watching: watching.in_language(language),
                stop: text!("Stop sharing").in_language(language),
            }
        }),
        stopped: Arc::new(stopped),
        problem: Arc::new(|problem| tracing::warn!(%problem, "Kodosi Screen")),
        owner,
    }))
}

fn beside_the_host() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let program = kodosi_os::fs::canonicalize(&program).unwrap_or(program);
    let folder = program.parent()?;
    Some(if cfg!(target_os = "macos") {
        folder.parent()?.join("Helpers/kodosi-screen")
    } else {
        folder.join(format!("kodosi-screen{}", std::env::consts::EXE_SUFFIX))
    })
}

impl Viewed for screen::Pipe {
    async fn send(&self, message: Vec<u8>) -> bool {
        Self::send(self, &message).await.is_ok()
    }

    async fn receive(&mut self) -> Option<Vec<u8>> {
        Self::receive(self).await.map(Into::into)
    }
}
