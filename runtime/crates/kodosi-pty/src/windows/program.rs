//! How Windows finds a program, and what it gets as its command line and environment.

use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    os::windows::ffi::OsStrExt as _,
    path::{Path, PathBuf},
};

use crate::{KodosiError, Result, TERMINAL_VARIABLES};

pub(super) fn resolve_program(program: &Path, working_dir: Option<&Path>) -> Result<PathBuf> {
    let candidate = if program.is_absolute() {
        program.to_owned()
    } else if program.components().count() > 1 {
        working_dir.map_or_else(|| program.to_owned(), |directory| directory.join(program))
    } else {
        program
            .to_str()
            .and_then(kodosi_os::process::find_executable)
            .unwrap_or_default()
    };
    if std::fs::symlink_metadata(&candidate).is_ok_and(|metadata| !metadata.is_dir()) {
        Ok(candidate)
    } else {
        Err(KodosiError::Spawn(format!(
            "command not found: {}",
            program.display()
        )))
    }
}

/// Whether a program runs others where this Windows does not list them.
pub(super) fn hides_its_programs(program: &Path) -> bool {
    let stem = program.file_stem().and_then(OsStr::to_str);
    let elsewhere = |stem: &str| {
        ["ssh", "wsl"]
            .iter()
            .any(|name| name.eq_ignore_ascii_case(stem))
    };
    stem.is_some_and(elsewhere) || is_system_bash(program)
}

fn is_system_bash(program: &Path) -> bool {
    let Some(root) = std::env::var_os("SystemRoot") else {
        return false;
    };
    program
        .file_stem()
        .is_some_and(|stem| stem.eq_ignore_ascii_case("bash"))
        && program.parent().is_some_and(|parent| {
            parent
                .as_os_str()
                .eq_ignore_ascii_case(Path::new(&root).join("System32"))
        })
}

fn is_batch(program: &Path) -> bool {
    program.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
    })
}

pub(super) fn command_line(program: &Path, arguments: &[String]) -> Result<(PathBuf, Vec<u16>)> {
    let mut line = Vec::new();
    if !is_batch(program) {
        push_argument(&mut line, program.as_os_str());
        for argument in arguments {
            line.push(u16::from(b' '));
            push_argument(&mut line, OsStr::new(argument));
        }
        line.push(0);
        return Ok((program.to_owned(), line));
    }
    let script = program
        .to_str()
        .filter(|script| safe_for_cmd(script) && !script.contains('"'));
    let Some(script) = script else {
        return Err(KodosiError::Spawn(format!(
            "the script path cannot run safely through cmd.exe: {}",
            program.display()
        )));
    };
    if let Some(argument) = arguments.iter().find(|argument| !safe_for_cmd(argument)) {
        return Err(KodosiError::Spawn(format!(
            "the argument cannot pass safely through cmd.exe: {argument}"
        )));
    }
    let shell = std::env::var_os("ComSpec").map_or_else(
        || {
            std::env::var_os("SystemRoot")
                .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
                .join(r"System32\cmd.exe")
        },
        PathBuf::from,
    );
    let mut command = format!("\"{script}\"");
    for argument in arguments {
        if argument.contains(' ') {
            command.push_str(" \"");
            command.push_str(argument);
            command.push('"');
        } else {
            command.push(' ');
            command.push_str(argument);
        }
    }
    push_argument(&mut line, shell.as_os_str());
    line.extend(format!(" /d /s /c \"{command}\"").encode_utf16());
    line.push(0);
    Ok((shell, line))
}

fn safe_for_cmd(value: &str) -> bool {
    !value.is_empty()
        && value.chars().all(|character| {
            character.is_alphanumeric() || " _-=.:/\\@+,#~[]{}$'".contains(character)
        })
}

fn push_argument(line: &mut Vec<u16>, argument: &OsStr) {
    let units: Vec<u16> = argument.encode_wide().collect();
    let space = u16::from(b' ');
    let tab = u16::from(b'\t');
    let quote = u16::from(b'"');
    let backslash = u16::from(b'\\');
    if !units.is_empty() && !units.iter().any(|unit| [space, tab, quote].contains(unit)) {
        line.extend(units);
        return;
    }
    line.push(quote);
    let mut backslashes = 0;
    for unit in units {
        if unit == backslash {
            backslashes += 1;
        } else {
            if unit == quote {
                line.extend(std::iter::repeat_n(backslash, backslashes + 1));
            }
            backslashes = 0;
        }
        line.push(unit);
    }
    line.extend(std::iter::repeat_n(backslash, backslashes));
    line.push(quote);
}

pub(super) fn environment_block(
    inherited: impl IntoIterator<Item = (OsString, OsString)>,
    overrides: &[(&str, &str)],
) -> Vec<u16> {
    let mut variables: BTreeMap<String, (OsString, OsString)> = BTreeMap::new();
    for (key, value) in inherited {
        let name = key.to_string_lossy().to_uppercase();
        if !name.is_empty() && name != "TERMINFO" {
            variables.insert(name, (key, value));
        }
    }
    for (key, value) in TERMINAL_VARIABLES.iter().chain(overrides).copied() {
        variables.insert(key.to_uppercase(), (key.into(), value.into()));
    }
    let mut block = Vec::new();
    for (key, value) in variables.values() {
        block.extend(key.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(line: &[u16]) -> String {
        String::from_utf16_lossy(&line[..line.len() - 1])
    }

    #[test]
    fn arguments_are_quoted_as_windows_reads_them() {
        let mut line = Vec::new();
        for (argument, expected) in [
            ("plain", "plain"),
            ("two words", "\"two words\""),
            ("", "\"\""),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r"C:\path with space\", r#""C:\path with space\\""#),
        ] {
            line.clear();
            push_argument(&mut line, OsStr::new(argument));
            assert_eq!(String::from_utf16_lossy(&line), expected);
        }
    }

    #[test]
    fn batch_launchers_run_through_cmd_with_safe_arguments_only() {
        let (application, line) = command_line(
            Path::new(r"C:\npm\claude.cmd"),
            &["--resume".into(), "abc-1".into()],
        )
        .unwrap();
        assert!(
            application
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with("cmd.exe")
        );
        assert!(arguments(&line).ends_with(r#" /d /s /c ""C:\npm\claude.cmd" --resume abc-1""#));
        for unsafe_argument in ["a&b", "%PATH%", "a|b", "a\"b", "!x!", "a^b", "a<b", ""] {
            assert!(
                command_line(Path::new(r"C:\npm\claude.cmd"), &[unsafe_argument.into()]).is_err()
            );
        }
        let (application, line) =
            command_line(Path::new(r"C:\Program Files\PowerShell\7\pwsh.exe"), &[]).unwrap();
        assert_eq!(
            application,
            Path::new(r"C:\Program Files\PowerShell\7\pwsh.exe")
        );
        assert_eq!(
            arguments(&line),
            r#""C:\Program Files\PowerShell\7\pwsh.exe""#
        );
    }

    #[test]
    fn bare_names_come_from_path_and_never_from_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let shadow = folder.path().join("cmd.exe");
        std::fs::write(&shadow, b"").unwrap();
        let resolved = resolve_program(Path::new("cmd"), Some(folder.path())).unwrap();
        assert_ne!(resolved, shadow);
        assert!(
            resolved
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
        );
        assert!(resolve_program(Path::new("kodosi-missing-program"), None).is_err());
    }
}
