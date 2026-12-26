//! What a link in a terminal, a chat or a document may do when a person opens it.

use std::path::{Component, Path, PathBuf};

use percent_encoding::percent_decode_str;
use serde::Serialize;
use url::Url;

use crate::{
    identity::{
        friends::parse_invite,
        link_code::{LinkSecret, scanned_link},
    },
    paths::Place,
    text::{is_hidden, written_out},
};

pub(crate) const MOST_CHARACTERS: usize = 8_192;

const PROGRAM_SCHEMES: [&str; 7] = [
    "about",
    "blob",
    "content",
    "data",
    "intent",
    "javascript",
    "vbscript",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkDecision {
    pub action: LinkAction,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub shown: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refusal: Option<LinkRefusal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkAction {
    Open,
    Ask,
    Refuse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkRefusal {
    Malformed,
    HiddenCharacters,
    MissingFile,
    Program,
    FileElsewhere,
    AddressElsewhere,
}

pub fn decide(value: &str, other_computer: Option<&str>) -> LinkDecision {
    let other = other_computer.filter(|name| !name.is_empty());
    if value.is_empty() || value.chars().nth(MOST_CHARACTERS).is_some() {
        return refuse(value, LinkRefusal::Malformed, None);
    }
    if has_hidden_characters(value) {
        return refuse(value, LinkRefusal::HiddenCharacters, None);
    }
    let target = match other {
        None => local_target(value),
        Some(_) => value.to_owned(),
    };
    let Ok(url) = Url::parse(&target) else {
        return other.map_or_else(
            || refuse(value, LinkRefusal::Malformed, None),
            |computer| refuse(value, LinkRefusal::FileElsewhere, Some(computer)),
        );
    };
    match url.scheme() {
        "http" | "https" => {
            if !target
                .get(url.scheme().len() + 1..)
                .is_some_and(|rest| rest.starts_with("//"))
            {
                return refuse(&target, LinkRefusal::Malformed, None);
            }
            if let Some(computer) = other
                && url.host_str().is_some_and(is_loopback)
            {
                return refuse(&target, LinkRefusal::AddressElsewhere, Some(computer));
            }
            let disguised = !url.username().is_empty() || url.password().is_some();
            decided(
                if disguised {
                    LinkAction::Ask
                } else {
                    LinkAction::Open
                },
                &url,
                &target,
            )
        }
        "mailto" if url.path().is_empty() => refuse(&target, LinkRefusal::Malformed, None),
        "mailto" => decided(LinkAction::Open, &url, &target),
        "file" => file_decision(&url, &target, other),
        scheme if PROGRAM_SCHEMES.contains(&scheme) => refuse(&target, LinkRefusal::Program, None),
        _ => decided(LinkAction::Ask, &url, &target),
    }
}

/// The file or folder of this computer that a link names.
#[cfg(feature = "host")]
pub(crate) fn file_here(link: &str) -> Option<PathBuf> {
    let target = decide(link, None).target?;
    Url::parse(&target).ok()?.to_file_path().ok()
}

/// What a text is for that a camera read or a link carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scanned {
    /// A friend invites the person.
    Invite,
    /// A trusted device lets this one join it.
    Join,
    /// A new device waits for this one to approve it.
    Approve,
}

pub fn scanned(text: &str) -> Option<Scanned> {
    if parse_invite(text).is_some() {
        return Some(Scanned::Invite);
    }
    Some(match scanned_link(text)?.secret {
        LinkSecret::Scanned(_) => Scanned::Join,
        LinkSecret::Typed(_) => Scanned::Approve,
    })
}

pub fn on_canvas(link: &str, home: &str, files: &[&str], tabs: &[&str]) -> Option<String> {
    if let Ok(address) = Url::parse(link)
        && matches!(address.scheme(), "http" | "https")
    {
        let page = |address: &Url| address.as_str().trim_end_matches('/').to_owned();
        let shown = tabs
            .iter()
            .filter_map(|tab| Url::parse(tab).ok())
            .any(|tab| page(&tab) == page(&address));
        return shown.then(|| crate::pipe::BROWSER_PIPE.to_owned());
    }
    let path = if let Ok(address) = Url::parse(link)
        && address.scheme() == "file"
    {
        if address
            .host_str()
            .is_some_and(|host| !host.is_empty() && !host.eq_ignore_ascii_case("localhost"))
        {
            return None;
        }
        let path = percent_decode_str(address.path()).decode_utf8().ok()?;
        let on_drive = path.strip_prefix('/').filter(|path| has_drive(path));
        on_drive.unwrap_or(&path).to_owned()
    } else {
        link.to_owned()
    };
    let place = Place::named(&path, Place::rooted(home).as_ref(), None)?;
    let is_there = |file: &&&str| {
        let file = Place::rooted(file);
        file.is_some_and(|file| place.within(&file).is_some_and(<[_]>::is_empty))
    };
    files.iter().find(is_there).map(|file| (*file).to_owned())
}

fn file_decision(url: &Url, target: &str, other: Option<&str>) -> LinkDecision {
    let path = || {
        percent_decode_str(url.path())
            .decode_utf8_lossy()
            .into_owned()
    };
    if url.query().is_some() || url.fragment().is_some() {
        return refuse(target, LinkRefusal::Malformed, None);
    }
    if let Some(computer) = other {
        return refuse(&path(), LinkRefusal::FileElsewhere, Some(computer));
    }
    let mut local = url.clone();
    if let Some(host) = url.host_str().filter(|host| !host.is_empty()) {
        if !is_this_computer(host) {
            return refuse(&path(), LinkRefusal::FileElsewhere, Some(host));
        }
        if local.set_host(None).is_err() {
            return refuse(target, LinkRefusal::Malformed, None);
        }
    }
    let Ok(named) = local.to_file_path() else {
        return refuse(target, LinkRefusal::Malformed, None);
    };
    let Some(file) = kodosi_os::fs::canonicalize(&named)
        .ok()
        .filter(|file| file.is_dir() || file.is_file())
    else {
        return refuse(&named.to_string_lossy(), LinkRefusal::MissingFile, None);
    };
    let shown = file.to_string_lossy().into_owned();
    match Url::from_file_path(&file) {
        Ok(opened) => LinkDecision {
            action: LinkAction::Open,
            target: Some(opened.into()),
            shown: written_out(&shown),
            refusal: None,
            place: None,
        },
        Err(()) => refuse(&shown, LinkRefusal::Malformed, None),
    }
}

fn local_target(value: &str) -> String {
    let path = if value == "~" || value.starts_with("~/") {
        kodosi_os::fs::home_dir()
            .map(|home| home.join(value.trim_start_matches('~').trim_start_matches('/')))
    } else if Url::parse(value).is_err() || cfg!(windows) && has_drive(value) {
        Ok(PathBuf::from(value))
    } else {
        return value.to_owned();
    };
    path.ok()
        .filter(|path| path.is_absolute())
        .and_then(|path| Url::from_file_path(normal(&path)).ok())
        .map_or_else(|| value.to_owned(), Into::into)
}

fn has_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

pub(crate) fn normal(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            part => normal.push(part),
        }
    }
    normal
}

fn is_this_computer(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || kodosi_os::process::host_name().is_some_and(|name| name.eq_ignore_ascii_case(host))
}

fn is_loopback(host: &str) -> bool {
    let name = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if ["localhost", "0.0.0.0", "::", "::1"].contains(&name.as_str())
        || name.ends_with(".localhost")
    {
        return true;
    }
    let parts = name.split('.').collect::<Vec<_>>();
    parts.len() == 4 && parts[0] == "127" && parts.iter().all(|part| part.parse::<u8>().is_ok())
}

fn has_hidden_characters(value: &str) -> bool {
    value.chars().any(is_hidden)
        || percent_decode_str(value)
            .decode_utf8_lossy()
            .chars()
            .any(is_hidden)
}

fn decided(action: LinkAction, url: &Url, target: &str) -> LinkDecision {
    LinkDecision {
        action,
        target: Some(url.as_str().to_owned()),
        shown: written_out(target),
        refusal: None,
        place: None,
    }
}

fn refuse(shown: &str, refusal: LinkRefusal, place: Option<&str>) -> LinkDecision {
    LinkDecision {
        action: LinkAction::Refuse,
        target: None,
        shown: written_out(shown),
        refusal: Some(refusal),
        place: place.map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(value: &str, other: Option<&str>) -> Option<(LinkRefusal, Option<String>)> {
        let decision = decide(value, other);
        decision.refusal.map(|refusal| (refusal, decision.place))
    }

    #[test]
    fn a_link_that_can_look_like_another_one_does_not_open() {
        let url = "https://example.com/file";
        for hidden in [
            '\0',
            '\n',
            '\u{1b}',
            '\u{200b}',
            '\u{2028}',
            '\u{2029}',
            '\u{202e}',
            '\u{e0041}',
        ] {
            let raw = hidden.to_string();
            let encoded =
                percent_encoding::utf8_percent_encode(&raw, percent_encoding::NON_ALPHANUMERIC)
                    .to_string();
            for at in 0..=url.len() {
                for marker in [&raw, &encoded] {
                    let mut value = url.to_owned();
                    value.insert_str(at, marker);
                    assert_eq!(
                        refusal(&value, None),
                        Some((LinkRefusal::HiddenCharacters, None)),
                        "{value:?}"
                    );
                }
            }
        }
        assert!(
            decide("https://example.com/\u{202E}x", None)
                .shown
                .contains("\\u{202E}")
        );
    }

    #[test]
    fn a_local_address_or_a_file_of_another_computer_names_that_computer() {
        let studio = Some("studio");
        for value in [
            "http://localhost:3000",
            "http://127.0.0.1:8080/x",
            "http://[::1]:5173",
            "http://app.localhost",
        ] {
            assert_eq!(
                refusal(value, studio),
                Some((LinkRefusal::AddressElsewhere, Some("studio".into()))),
                "{value}"
            );
        }
        assert_eq!(
            refusal("file://elsewhere-host/etc/hosts", None),
            Some((LinkRefusal::FileElsewhere, Some("elsewhere-host".into())))
        );
        for value in [
            "file:///home/ana/notes.md",
            "/home/ana/notes.md",
            "src/main.rs",
        ] {
            assert_eq!(
                refusal(value, studio),
                Some((LinkRefusal::FileElsewhere, Some("studio".into()))),
                "{value}"
            );
        }
        assert_eq!(
            decide("http://studio.local:3000", studio).action,
            LinkAction::Open
        );
        assert_eq!(
            decide("http://127.example.com", studio).action,
            LinkAction::Open
        );
        assert_eq!(
            decide("http://localhost:3000", None).action,
            LinkAction::Open
        );
    }

    #[test]
    fn a_code_that_is_damaged_or_for_something_else_is_not_the_one_that_a_camera_waits_for() {
        let user = "11111111-1111-1111-1111-111111111111";
        let [join, approve] = [
            LinkSecret::scanned().unwrap(),
            LinkSecret::Typed("TAFX-E5HG-TN8E".to_owned()),
        ]
        .map(|secret| secret.link(user));
        assert_eq!(scanned(&format!(" {join}\n")), Some(Scanned::Join));
        assert_eq!(scanned(&approve), Some(Scanned::Approve));
        for damaged in [
            &join[..join.len() - 1],
            &approve[..approve.len() - 1],
            &join.replace(user, ""),
            &join.replace("/join/", "/approve/"),
            "kodosi://device/join/",
            "https://example.com",
        ] {
            assert_eq!(scanned(damaged), None, "{damaged}");
        }
    }

    #[test]
    fn a_link_to_another_app_asks_and_one_that_runs_code_does_not_open() {
        assert_eq!(decide("vscode://file/a.rs", None).action, LinkAction::Ask);
        assert_eq!(
            decide("https://bank.example@evil.example/login", None).action,
            LinkAction::Ask
        );
        for value in [
            "javascript:alert(1)",
            "data:text/html,<script>x</script>",
            "intent://x#Intent;end",
        ] {
            assert_eq!(
                refusal(value, None).map(|r| r.0),
                Some(LinkRefusal::Program),
                "{value}"
            );
        }
        for value in [
            "https://",
            "https:relative",
            "https:\\\\example.com",
            "https://exa mple.com/",
            "src/main.rs",
        ] {
            assert_eq!(
                refusal(value, None).map(|r| r.0),
                Some(LinkRefusal::Malformed),
                "{value}"
            );
        }
        assert_eq!(
            refusal("mailto:", None).map(|r| r.0),
            Some(LinkRefusal::Malformed)
        );
        assert_eq!(
            decide("mailto:ana@example.com", None).action,
            LinkAction::Open
        );
    }
}
