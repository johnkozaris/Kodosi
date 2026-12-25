//! How Unix finds a program, and the command that starts it in a terminal.

use std::{
    env,
    path::{Path, PathBuf},
};

use tokio::process::Command;

use crate::{KodosiError, Result, Start, TERMINAL_VARIABLES, prompt_marks};

/// A shell that gets no arguments starts as a login shell and marks its prompts.
pub(super) fn command(start: &Start<'_>) -> Result<Command> {
    let program = resolve_program(start.program, start.directory).ok_or_else(|| {
        KodosiError::Spawn(format!("command not found: {}", start.program.display()))
    })?;
    let mut command = Command::new(&program);
    command.args(start.arguments);
    let login_shell = login_shell_name(&program).filter(|_| start.arguments.is_empty());
    if let Some(shell) = login_shell {
        command.arg0(format!("-{shell}"));
        command.env("SHELL", &program);
    }
    if let Some(directory) = start.directory {
        command.current_dir(directory);
    }
    if env::var_os("LANG").is_none() && env::var_os("LC_ALL").is_none() {
        command.env("LANG", "en_US.UTF-8");
    }
    command
        .env_remove("TERMINFO")
        .envs(TERMINAL_VARIABLES)
        .envs(start.environment.iter().copied())
        .kill_on_drop(true);
    if let (Some(shell), Some(folder)) = (login_shell, start.prompt_marks) {
        prompt_marks::add(shell, &program, folder, start.environment, &mut command);
    }
    Ok(command)
}

const LOGIN_SHELLS: [&str; 8] = ["bash", "csh", "dash", "fish", "ksh", "sh", "tcsh", "zsh"];

fn login_shell_name(program: &Path) -> Option<&str> {
    let name = program.file_name()?.to_str()?;
    LOGIN_SHELLS.contains(&name).then_some(name)
}

fn find_executable(candidate: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;

    let metadata = candidate.metadata().ok()?;
    (metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .then(|| candidate.to_path_buf())
}

fn resolve_program(program: &Path, working_dir: Option<&Path>) -> Option<PathBuf> {
    if program.is_absolute() {
        return find_executable(program);
    }
    if program.components().count() > 1 {
        return find_executable(
            &working_dir.map_or_else(|| program.to_owned(), |cwd| cwd.join(program)),
        );
    }
    let paths = env::var_os("PATH")?;
    for path in env::split_paths(&paths) {
        if let Some(resolved) = find_executable(
            &working_dir.map_or_else(|| path.join(program), |cwd| cwd.join(&path).join(program)),
        ) {
            return Some(resolved);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_shell_name_does_not_search_the_project_before_path() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        let shadow = root.path().join("sh");
        std::fs::write(&shadow, "#!/bin/sh\nexit 42\n").unwrap();
        std::fs::set_permissions(&shadow, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_ne!(
            resolve_program(Path::new("sh"), Some(root.path())),
            Some(shadow)
        );
    }
}
