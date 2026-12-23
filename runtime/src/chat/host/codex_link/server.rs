//! The server of Codex that runs for one session.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

#[cfg(target_os = "macos")]
use std::sync::{Arc, Mutex, PoisonError, Weak};

use super::{END, NAME, START, address};

const START_STEP: Duration = Duration::from_millis(10);

#[cfg(unix)]
pub(in crate::chat::host) async fn end_left_servers(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for socket in entries.flatten().map(|entry| entry.path()) {
        let left = socket.extension().is_some_and(|kind| kind == "sock")
            && socket
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(NAME));
        if !left {
            continue;
        }
        if let Ok(stream) = kodosi_os::ipc::connect_file(&socket).await
            && let Some(server) = kodosi_os::ipc::peer_pid(&stream)
        {
            drop(stream);
            tracing::info!(server, "a server of Codex that an earlier host left ends");
            end_left(server, &socket).await;
        }
        drop(std::fs::remove_file(&socket));
    }
}

#[cfg(unix)]
async fn end_left(server: u32, socket: &Path) {
    kodosi_os::process::end_group(server, false);
    let ended = async {
        while kodosi_os::ipc::connect_file(socket).await.is_ok() {
            tokio::time::sleep(START_STEP).await;
        }
    };
    if tokio::time::timeout(END, ended).await.is_err() {
        kodosi_os::process::end_group(server, true);
    }
}

pub(in crate::chat::host) struct ServerAddress {
    pub(in crate::chat::host) socket: PathBuf,
    #[cfg(target_os = "macos")]
    pub(in crate::chat::host) packages: Arc<Packages>,
}

pub(super) struct Server {
    child: tokio::process::Child,
    group: kodosi_os::process::Group,
    socket: PathBuf,
    #[cfg(target_os = "macos")]
    _package: Option<Arc<Package>>,
}

#[cfg(target_os = "macos")]
struct Package {
    installed: (u64, u64),
    folder: tempfile::TempDir,
}

#[cfg(target_os = "macos")]
impl Package {
    fn program(&self) -> PathBuf {
        self.folder.path().join("bin/codex")
    }
}

#[cfg(target_os = "macos")]
pub(in crate::chat::host) struct Packages {
    folder: PathBuf,
    current: Mutex<Weak<Package>>,
}

#[cfg(target_os = "macos")]
impl Packages {
    pub(in crate::chat::host) async fn open(root: &Path) -> Arc<Self> {
        let folder = root.join("codex-packages");
        drop(tokio::fs::remove_dir_all(&folder).await);
        Arc::new(Self {
            folder,
            current: Mutex::new(Weak::new()),
        })
    }

    async fn for_server(self: &Arc<Self>, program: &Path) -> Option<Arc<Package>> {
        let source = program.parent()?.parent()?;
        if !program.ends_with("bin/codex") || !source.parent()?.ends_with("Caskroom/codex") {
            return None;
        }
        let source = source.to_owned();
        let packages = Arc::clone(self);
        tokio::task::spawn_blocking(move || packages.keep(&source))
            .await
            .ok()?
            .inspect_err(
                |error| tracing::warn!(%error, "could not keep Codex's package for this session"),
            )
            .ok()
    }

    fn keep(&self, source: &Path) -> std::io::Result<Arc<Package>> {
        use std::os::unix::fs::MetadataExt as _;

        const MOST_ENTRIES: usize = 128;

        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let metadata = source.join("bin/codex").metadata()?;
        let installed = (metadata.dev(), metadata.ino());
        if let Some(package) = current.upgrade()
            && package.installed == installed
        {
            return Ok(package);
        }
        kodosi_os::fs::create_private_dir(&self.folder)?;
        let folder = tempfile::tempdir_in(&self.folder)?;
        kodosi_os::fs::clone_dir(source, folder.path(), MOST_ENTRIES)?;
        if !folder.path().join("bin/codex-code-mode-host").is_file() {
            return Err(std::io::Error::other(
                "the Codex package has no tool runner",
            ));
        }
        let package = Arc::new(Package { installed, folder });
        *current = Arc::downgrade(&package);
        Ok(package)
    }
}

impl Server {
    fn spawn(
        start: &kodosi_pty::ProcessStart,
        socket: &Path,
        program: &Path,
    ) -> std::io::Result<tokio::process::Child> {
        let mut command = tokio::process::Command::new(program);
        command
            .arg("app-server")
            .arg("--listen")
            .arg(address(socket).unwrap_or_default())
            .args(settings(&start.arguments))
            .arg("-c")
            .arg(crate::agents::codex_instructions(
                crate::agents::CONTEXT.trim(),
            ))
            .args(["-c", "tools.update_plan.enabled=true"])
            .env_clear()
            .envs(start.variables.iter().map(|(name, value)| (name, value)))
            .current_dir(&start.directory)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        kodosi_os::process::without_terminal(command.as_std_mut());
        command.spawn()
    }

    pub(super) async fn start(
        start: &kodosi_pty::ProcessStart,
        address: &ServerAddress,
    ) -> std::io::Result<Self> {
        let socket = &address.socket;
        if socket.symlink_metadata().is_ok() {
            std::fs::remove_file(socket)?;
        }
        let spawn = |program: &Path| Self::spawn(start, socket, program);
        #[cfg(target_os = "macos")]
        let (child, package) = if let Some(package) =
            address.packages.for_server(&start.program).await
            && let Ok(child) = spawn(&package.program()).inspect_err(
                |error| tracing::warn!(%error, "starting Codex from the installed package"),
            ) {
            (child, Some(package))
        } else {
            (spawn(&start.program)?, None)
        };
        #[cfg(not(target_os = "macos"))]
        let child = spawn(&start.program)?;
        let pid = child
            .id()
            .ok_or_else(|| std::io::Error::other("the server ended as it started"))?;
        let group = kodosi_os::process::Group::of(pid)?;
        let mut server = Self {
            child,
            group,
            socket: socket.to_owned(),
            #[cfg(target_os = "macos")]
            _package: package,
        };
        let begun = tokio::time::Instant::now();
        loop {
            if kodosi_os::ipc::connect_file(socket).await.is_ok() {
                return Ok(server);
            }
            if server.child.try_wait()?.is_some() || begun.elapsed() > START {
                return Err(std::io::Error::other("the server does not take programs"));
            }
            tokio::time::sleep(START_STEP).await;
        }
    }

    pub(super) async fn stop(mut self) {
        if self.child.id().is_some() {
            self.group.end(false);
            drop(tokio::time::timeout(END, self.child.wait()).await);
        }
        self.group.end(true);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.group.end(true);
        drop(std::fs::remove_file(&self.socket));
    }
}

fn settings(arguments: &[String]) -> Vec<&str> {
    let mut settings = Vec::new();
    let mut rest = arguments
        .iter()
        .skip(1)
        .map(String::as_str)
        .take_while(|arg| *arg != "--");
    while let Some(argument) = rest.next() {
        match argument {
            "-c" | "--config" | "--enable" | "--disable" => {
                if let Some(value) = rest.next() {
                    settings.extend([argument, value]);
                }
            }
            _ if ["-c=", "--config=", "--enable=", "--disable="]
                .iter()
                .any(|flag| argument.starts_with(flag)) =>
            {
                settings.push(argument);
            }
            _ => {}
        }
    }
    settings
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn codex_tools_survive_upgrade_until_the_last_server_stops() {
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let root = kodosi_os::fs::canonicalize(temp.path()).unwrap();
        let packages = super::Packages::open(&root).await;
        let cask = root.join("Caskroom/codex");
        let tool = "codex-code-mode-host";
        let install = |version: &str| {
            let bin = cask.join(version).join("bin");
            fs::create_dir_all(&bin).unwrap();
            fs::write(bin.join("codex"), "server").unwrap();
            fs::write(bin.join(tool), version).unwrap();
            bin.join("codex")
        };
        let old = install("first");
        let first = packages.for_server(&old).await.unwrap();
        let second = packages.for_server(&old).await.unwrap();
        assert_eq!(first.program(), second.program());
        let kept = first.program().with_file_name(tool);
        drop(first);

        let new = install("second");
        fs::remove_dir_all(cask.join("first")).unwrap();
        let next = packages.for_server(&new).await.unwrap();
        assert_eq!(fs::read_to_string(&kept).unwrap(), "first");
        assert_eq!(
            fs::read_to_string(next.program().with_file_name(tool)).unwrap(),
            "second"
        );
        drop(second);
        assert!(!kept.exists());
        let left = std::sync::Arc::into_inner(next).unwrap().folder.keep();

        drop(super::Packages::open(&root).await);
        assert!(!left.exists());
        assert_eq!(
            fs::read_to_string(new.with_file_name(tool)).unwrap(),
            "second"
        );
    }

    #[test]
    fn codex_keeps_prompt_text_out_of_server_settings() {
        let arguments = [
            "codex",
            "--enable",
            "feature",
            "-c",
            "key=value",
            "--",
            "--config=prompt",
        ]
        .map(str::to_owned);
        assert_eq!(
            super::settings(&arguments),
            ["--enable", "feature", "-c", "key=value"]
        );
    }
}
