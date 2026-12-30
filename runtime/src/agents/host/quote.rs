//! Words that a shell takes as they are.

use std::path::Path;

pub(crate) fn variable_word(shell: &Path, prefix: &str, variable: &str) -> String {
    match shell_name(shell).as_str() {
        "pwsh" | "powershell" => format!("\"{prefix}$env:{variable}\""),
        "cmd" => format!("\"{prefix}%{variable}%\""),
        "nu" => format!("$\"{prefix}($env.{variable})\""),
        _ => format!("\"{prefix}${variable}\""),
    }
}

/// A command with a variable for it alone, whose value has no quotes in it. PowerShell and cmd have no
/// word for that. The variable stays there, so a command without a value takes the last one back.
pub(super) fn with_variable(shell: &Path, variable: &str, value: &str, command: &str) -> String {
    let (start, end, stays) = around_value(shell, variable);
    if value.is_empty() && !stays {
        return command.to_owned();
    }
    format!("{start}{value}{end}{command}")
}

/// The command alone.
pub(super) fn without_variable<'line>(
    shell: &Path,
    variable: &str,
    line: &'line str,
) -> &'line str {
    let (start, end, _) = around_value(shell, variable);
    let command = line.strip_prefix(&start);
    let command = command.and_then(|rest| rest.split_once(end));
    command.map_or(line, |(_, command)| command)
}

/// What stands around the value, and whether the variable stays in the shell.
fn around_value(shell: &Path, variable: &str) -> (String, &'static str, bool) {
    match shell_name(shell).as_str() {
        "pwsh" | "powershell" => (format!("$env:{variable}='"), "'; ", true),
        "cmd" => (format!("set \"{variable}="), "\"& ", true),
        _ => (format!("{variable}='"), "' ", false),
    }
}

pub(crate) fn shell_name(shell: &Path) -> String {
    shell
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn quote(shell: &Path, text: &str) -> String {
    let shell = shell_name(shell);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    if shell == "cmd" {
        return quote_part(&shell, &text.replace(['\n', '\t'], " "));
    }
    let mut parts = Vec::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find(['\n', '\t']) {
        if at > 0 {
            parts.push(quote_part(&shell, &rest[..at]));
        }
        parts.push(escape(&shell, rest.as_bytes()[at] == b'\n').to_owned());
        rest = &rest[at + 1..];
    }
    if !rest.is_empty() || parts.is_empty() {
        parts.push(quote_part(&shell, rest));
    }
    match shell.as_str() {
        "pwsh" | "powershell" if parts.len() > 1 => format!("({})", parts.join("+")),
        "nu" if parts.len() > 1 => format!("({})", parts.join(" ++ ")),
        _ => parts.concat(),
    }
}

fn escape(shell: &str, line_break: bool) -> &'static str {
    match (shell, line_break) {
        ("pwsh" | "powershell", true) => "\"`n\"",
        ("pwsh" | "powershell", false) => "\"`t\"",
        ("nu", true) => r#""\n""#,
        ("nu", false) => r#""\t""#,
        ("fish", true) => r"\n",
        ("fish", false) => r"\t",
        (_, true) => r"$'\n'",
        (_, false) => r"$'\t'",
    }
}

pub(crate) fn quote_part(shell: &str, text: &str) -> String {
    match shell {
        "fish" => format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'")),
        "pwsh" | "powershell" => {
            let mut word = String::from("'");
            for character in text.chars() {
                if matches!(
                    character,
                    '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}'
                ) {
                    word.push(character);
                }
                word.push(character);
            }
            word.push('\'');
            word
        }
        "cmd" => {
            let mut word = String::from("\"");
            let mut slashes = 0;
            for character in text.chars() {
                match character {
                    '\\' => slashes += 1,
                    '"' => {
                        word.push_str(&"\\".repeat(slashes * 2 + 1));
                        slashes = 0;
                    }
                    _ => {
                        word.push_str(&"\\".repeat(slashes));
                        slashes = 0;
                    }
                }
                if character != '\\' {
                    word.push(character);
                }
            }
            word.push_str(&"\\".repeat(slashes * 2));
            word.push('"');
            word
        }
        "nu" => {
            let longest = text.split(|c| c != '#').map(str::len).max().unwrap_or(0);
            let hashes = "#".repeat(longest + 1);
            format!("r{hashes}'{text}'{hashes}")
        }
        _ => format!("'{}'", text.replace('\'', r"'\''")),
    }
}

pub(super) fn shell_word(value: &str) -> Option<String> {
    if value.is_empty() || value.contains(['\'', '\n', '\r']) {
        return None;
    }
    if needs_no_quotes(value) {
        Some(value.to_owned())
    } else {
        Some(format!("'{value}'"))
    }
}

fn needs_no_quotes(word: &str) -> bool {
    word.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"._-/:=@+".contains(&byte))
}

pub(crate) fn as_shell_word(shell: &Path, word: &str) -> String {
    if !word.is_empty() && needs_no_quotes(word) {
        word.to_owned()
    } else {
        quote(shell, word)
    }
}
