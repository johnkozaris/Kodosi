//! Programs: who runs, who started them, how they start and how they end.

use std::{ffi::OsStr, path::PathBuf};

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod helper;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
pub use helper::{Helper, spawn_helper};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

pub use imp::{
    EndRequest, Group, allow_foreground, default_shell, detach, is_running, reset_signals,
    session_environment, without_terminal,
};
#[cfg(unix)]
pub use unix::{end_group, prepare_child, raise_open_file_limit};
#[cfg(windows)]
pub use windows::closing_job;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Identity {
    pub pid: u32,
    started: u64,
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
impl Identity {
    pub fn of(pid: u32) -> Option<Self> {
        #[cfg(unix)]
        let (started, _) = imp::birth(pid)?;
        #[cfg(windows)]
        let started = imp::started(pid)?;
        Some(Self { pid, started })
    }

    pub fn live(self) -> bool {
        Self::of(self.pid) == Some(self)
    }

    pub fn descends_from(self, root: Self) -> bool {
        if self.pid == root.pid {
            return self == root && self.live();
        }
        #[cfg(unix)]
        let birth = imp::birth;
        #[cfg(windows)]
        let birth = {
            let Some(parents) = imp::parents() else {
                return false;
            };
            move |pid| Some((imp::started(pid)?, *parents.get(&pid)?))
        };
        let mut pid = self.pid;
        let mut newest = self.started;
        for _ in 0..64 {
            let Some((started, parent)) = birth(pid) else {
                return false;
            };
            if started > newest {
                return false;
            }
            if pid == root.pid {
                return started == root.started && self.live();
            }
            if parent <= 1 || parent == pid {
                return false;
            }
            pid = parent;
            newest = started;
        }
        false
    }

    pub fn runs(self, program: &std::path::Path) -> bool {
        let (Some(exe), Ok(wanted)) = (imp::executable(self.pid), crate::fs::canonicalize(program))
        else {
            return false;
        };
        crate::fs::canonicalize(&exe).is_ok_and(|actual| actual == wanted) && self.live()
    }
}

// Linux fails an exec with ETXTBSY while a child that another test forked holds a writable fd.
#[cfg(all(unix, feature = "test-programs"))]
pub fn write_program(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;

    let mut shell = std::process::Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 700 "$1""#, "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    if let Some(mut input) = shell.stdin.take() {
        input.write_all(text.as_bytes())?;
    }
    shell
        .wait()?
        .success()
        .ok_or_else(|| std::io::Error::other("the shell did not write the program"))
}

pub fn find_executable(name: &str) -> Option<PathBuf> {
    find_executables_in(name, &std::env::var_os("PATH")?).next()
}

pub fn find_executables_in<'a>(
    name: &'a str,
    paths: &'a OsStr,
) -> impl Iterator<Item = PathBuf> + 'a {
    let named = !name.is_empty() && !name.contains(['/', '\\']);
    named
        .then(|| imp::find_executables(name, paths))
        .into_iter()
        .flatten()
}

pub fn computer_name() -> Option<String> {
    imp::computer_name()
        .map(|name| name.trim().trim_end_matches(".local").to_owned())
        .filter(|name| !name.is_empty())
}

pub fn host_name() -> Option<String> {
    imp::host_name().filter(|name| !name.is_empty())
}

pub fn machine_id() -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let id = std::fs::read_to_string("/etc/machine-id").ok()?;
    let id = id.trim();
    (id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| id.to_owned())
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux", windows)))]
mod tests {
    use super::Identity;
    use std::{
        io::Read as _,
        process::{Command, Stdio},
    };

    #[test]
    fn caller_and_terminal_must_both_be_the_original_live_processes() {
        const CHILD: &str = "KODOSI_TEST_CALLER";
        if std::env::var_os(CHILD).is_some() {
            std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
            return;
        }
        let root = Identity::of(std::process::id()).unwrap();
        let mut process = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "process::tests::caller_and_terminal_must_both_be_the_original_live_processes",
            ])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let child = Identity::of(process.id()).unwrap();
        let replaced = |id: Identity| Identity {
            started: id.started.wrapping_add(1),
            ..id
        };
        assert!(child.descends_from(root));
        assert!(!child.descends_from(replaced(root)));
        assert!(!replaced(child).descends_from(root));
        assert!(process.wait().unwrap().success());
        assert!(!child.descends_from(root));
    }
}
