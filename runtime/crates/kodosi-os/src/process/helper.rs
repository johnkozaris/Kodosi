use std::{io, process::ExitStatus};

use tokio::process::{Child, Command};

use super::{Group, without_terminal};

/// An isolated background command. Drain piped output before waiting so a
/// cancelled read also stops descendants that inherited those pipes.
pub struct Helper {
    pub child: Child,
    group: Option<Group>,
}

pub fn spawn_helper(command: &mut Command) -> io::Result<Helper> {
    without_terminal(command.as_std_mut());
    let mut child = command.kill_on_drop(true).spawn()?;
    let pid = child
        .id()
        .ok_or_else(|| io::Error::other("missing helper process ID"))?;
    let group = match Group::of(pid) {
        Ok(group) => Some(group),
        // A short Windows command can exit before it is assigned to a job.
        Err(_) if child.try_wait()?.is_some() => None,
        Err(error) => return Err(error),
    };
    Ok(Helper { child, group })
}

impl Helper {
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        self.child.wait().await
    }

    pub fn start_kill(&mut self) -> io::Result<()> {
        self.stop_group();
        self.child.start_kill()
    }

    fn stop_group(&mut self) {
        // Once the leader is reaped its ID can belong to another process.
        if self.child.id().is_some()
            && let Some(group) = self.group.take()
        {
            group.end(true);
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stop_group();
    }
}
