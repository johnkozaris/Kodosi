use super::{Flag, Known, Mode, PLAIN};
use crate::agents::host::{
    Agent, AgentModels, Notes, Permissions, as_shell_word, cursor_plugin,
    manage::{is_higher, page, version_in},
    models::{Cli, MOST_MODELS, model},
};

pub(super) static KNOWN: Known = Known {
    install: if cfg!(windows) {
        "irm 'https://cursor.com/install?win32=true' | iex"
    } else {
        "curl https://cursor.com/install -fsS | bash"
    },
    update: None,
    newest: |web, _| {
        Box::pin(async move {
            let page = page(web, "https://cursor.com/install").await?;
            stamp_in(&page).map(str::to_owned)
        })
    },
    version_in: |text| {
        stamp_in(text)
            .map(str::to_owned)
            .or_else(|| version_in(text))
    },
    is_newer,
    permissions: Mode {
        starts: &[
            (Permissions::Ask, &[]),
            (Permissions::Unrestricted, &["--force"]),
        ],
        lines: &[
            (Permissions::Ask, "/run-everything off"),
            (Permissions::Unrestricted, "/run-everything on"),
        ],
        flags: &[
            Flag::Alone("--force", Some(Permissions::Unrestricted)),
            Flag::Alone("-f", Some(Permissions::Unrestricted)),
            Flag::Alone("--yolo", Some(Permissions::Unrestricted)),
        ],
        usual: Some(Permissions::Ask),
    },
    noted,
    lacks_note,
    models: |cli| Box::pin(models(cli)),
    ..PLAIN
};

/// Cursor names a version by its day and the start of its commit: 2026.11.04-a1b2c3d.
fn stamp_in(text: &str) -> Option<&str> {
    text.match_indices('-').find_map(|(dash, _)| {
        let from = dash.checked_sub(10)?;
        let mut day = text.get(from..dash)?.bytes().enumerate();
        let day = day.all(|(at, sign)| match at {
            4 | 7 => sign == b'.',
            _ => sign.is_ascii_digit(),
        });
        let commit = text[dash + 1..].bytes();
        let commit = commit.take_while(u8::is_ascii_hexdigit).count();
        (day && commit >= 6).then(|| &text[from..=dash + commit])
    })
}

fn is_newer(installed: &str, newest: &str) -> bool {
    let stamp = |version| stamp_in(version)?.split_once('-');
    match (stamp(installed), stamp(newest)) {
        (Some((then, own)), Some((day, build))) => day > then || day == then && build != own,
        _ => is_higher(installed, newest),
    }
}

fn plugin(notes: &Notes) -> Option<String> {
    cursor_plugin(&notes.folder).filter(|_| notes.installed.cursor_plugins)
}

fn noted(command: &str, notes: &Notes) -> Option<String> {
    let plugin = as_shell_word(&notes.shell, &plugin(notes)?);
    Some(format!("{command} --plugin-dir {plugin}"))
}

fn lacks_note(arguments: &[String], _: Option<&str>, notes: &Notes) -> bool {
    plugin(notes).is_some_and(|plugin| {
        !arguments
            .windows(2)
            .any(|pair| pair[0] == "--plugin-dir" && pair[1] == plugin)
    })
}

async fn models(cli: &Cli<'_>) -> AgentModels {
    let listed = cli.run(&["models"]).await.unwrap_or_default();
    let models = listed.lines().filter_map(|line| {
        let (id, name) = line.trim().split_once(" - ")?;
        let name = ["(current)", "(default)"]
            .iter()
            .fold(name.trim(), |name, mark| {
                name.trim_end_matches(mark).trim_end()
            });
        let id = Some(id).filter(|id| !id.contains(char::is_whitespace))?;
        model(Agent::Cursor, id, name, Vec::new())
    });
    AgentModels {
        models: models.take(MOST_MODELS).collect(),
        efforts: Vec::new(),
    }
}
