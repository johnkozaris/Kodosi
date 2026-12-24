//! The limits of what an app, a command or another computer gives. A type says them where it
//! declares its fields. What several fields owe each other stands in `validate.rs`.

use super::{MAX_COMMAND_BYTES, parse_id};
use crate::{Error, Result, canvas::MOST_ARGUMENTS};

const MOST_NAME: usize = 128;
const MOST_CHOICE: usize = 128;
const MOST_PATH: usize = 4096;
const MOST_COMMAND: usize = 1024;

/// What says its own limits.
pub(crate) trait Checked {
    fn check(&self) -> Result<()>;

    fn is_valid(&self) -> bool {
        self.check().is_ok()
    }
}

impl<T: Checked> Checked for Option<T> {
    fn check(&self) -> Result<()> {
        self.iter().try_for_each(T::check)
    }
}

impl<T: Checked> Checked for Vec<T> {
    fn check(&self) -> Result<()> {
        self.iter().try_for_each(T::check)
    }
}

/// A field with one text, perhaps one, or several.
pub(crate) trait Texts {
    fn texts(&self) -> impl Iterator<Item = &str>;
}

impl Texts for str {
    fn texts(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self)
    }
}

impl Texts for String {
    fn texts(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.as_str())
    }
}

impl Texts for Option<String> {
    fn texts(&self) -> impl Iterator<Item = &str> {
        self.as_deref().into_iter()
    }
}

impl Texts for Vec<String> {
    fn texts(&self) -> impl Iterator<Item = &str> {
        self.iter().map(String::as_str)
    }
}

pub(crate) fn invalid<T>(refusal: impl Into<String>) -> Result<T> {
    Err(Error::Invalid(refusal.into()))
}

fn each(
    value: &(impl Texts + ?Sized),
    fits: impl Fn(&str) -> bool,
    refusal: impl FnOnce() -> String,
) -> Result<()> {
    if value.texts().all(fits) {
        Ok(())
    } else {
        invalid(refusal())
    }
}

/// A rule that only one field has.
pub(crate) fn that<T: ?Sized>(
    value: &T,
    _name: &str,
    fits: impl FnOnce(&T) -> bool,
    refusal: &str,
) -> Result<()> {
    if fits(value) {
        Ok(())
    } else {
        invalid(refusal)
    }
}

pub(crate) fn at_most<T>(value: &Vec<T>, name: &str, most: usize) -> Result<()> {
    that(
        value,
        name,
        |value| value.len() <= most,
        &format!("{name} has more than {most} entries"),
    )
}

/// The entries of a list have limits of their own.
pub(crate) fn each_one(value: &impl Checked, _name: &str) -> Result<()> {
    value.check()
}

pub(crate) fn id(value: &impl Texts, _name: &str) -> Result<()> {
    value.texts().try_for_each(|id| parse_id(id).map(drop))
}

/// One line without anything hidden in it.
pub(crate) fn text(value: &(impl Texts + ?Sized), name: &str, most: usize) -> Result<()> {
    let plain = |text: &str| !text.is_empty() && !text.chars().any(char::is_control);
    each(
        value,
        |text| plain(text) && text.len() <= most,
        || format!("{name} must contain 1 to {most} bytes without control characters"),
    )
}

/// Like `text`, and more than blanks.
pub(crate) fn words(value: &(impl Texts + ?Sized), name: &str, most: usize) -> Result<()> {
    text(value, name, most)?;
    value
        .texts()
        .try_for_each(|line| text(line.trim(), name, most))
}

/// What a person calls a session or a project: one line, and more than blanks. A person types it, so
/// it is refused in words for a person.
pub(crate) fn name(value: &(impl Texts + ?Sized), _name: &str) -> Result<()> {
    value.texts().try_for_each(|name| {
        Err(Error::Refused(if name.trim().is_empty() {
            text!("Give it a name.")
        } else if name.len() > MOST_NAME {
            text!("This name is too long. Use a shorter one.")
        } else if name.chars().any(char::is_control) {
            text!("Use a name without line breaks or hidden characters.")
        } else {
            return Ok(());
        }))
    })
}

/// What an agent offers for choice, such as a model.
pub(crate) fn choice(value: &impl Texts, _name: &str) -> Result<()> {
    text(value, "choice", MOST_CHOICE)
}

/// The command line of a session. A person types it, so it is refused in words for a person.
pub(crate) fn command_line(value: &(impl Texts + ?Sized), _name: &str) -> Result<()> {
    let plain = |line: &str| !line.trim().is_empty() && !line.chars().any(char::is_control);
    if value
        .texts()
        .all(|line| plain(line) && line.len() <= MOST_COMMAND)
    {
        return Ok(());
    }
    Err(Error::Refused(text!(
        "The command must fit on one line and have at most {most} characters.",
        most = MOST_COMMAND
    )))
}

/// Several lines that someone wrote. They too are refused in words for a person.
pub(crate) fn writing(value: &(impl Texts + ?Sized), _name: &str, most: usize) -> Result<()> {
    let hidden = |letter: char| letter.is_control() && !matches!(letter, '\n' | '\r' | '\t');
    let written = |text: &str| !text.trim().is_empty() && !text.contains(hidden);
    if value
        .texts()
        .all(|text| written(text) && text.len() <= most)
    {
        return Ok(());
    }
    Err(Error::Refused(text!("The text is empty or too long.")))
}

pub(crate) fn bounded(value: &impl Texts, name: &str, most: usize) -> Result<()> {
    each(
        value,
        |text| text.len() <= most && !text.contains('\0'),
        || format!("{name} has more than {most} bytes"),
    )
}

pub(crate) fn given(value: &impl Texts, name: &str) -> Result<()> {
    each(
        value,
        |text| !text.is_empty(),
        || format!("{name} is missing"),
    )
}

pub(crate) fn words_for_people(
    value: &Option<crate::text::Text>,
    name: &str,
    most: usize,
) -> Result<()> {
    bounded(&value.as_ref().map(ToString::to_string), name, most)
}

pub(crate) fn directory(value: &(impl Texts + ?Sized), name: &str) -> Result<()> {
    path(value, name, "working directory")
}

/// A path of any system, without a step up.
pub(crate) fn path(value: &(impl Texts + ?Sized), _name: &str, label: &str) -> Result<()> {
    text(value, label, MOST_PATH)?;
    let absolute = |path: &str| {
        path.starts_with('/')
            || path.starts_with(r"\\")
            || matches!(path.as_bytes(), [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic())
    };
    let straight = |path: &str| path.split(['/', '\\']).all(|part| part != "..");
    each(
        value,
        |path| absolute(path) && straight(path),
        || format!("{label} must be absolute without parent traversal"),
    )
}

/// Files of this computer, by their absolute paths.
pub(crate) fn files(value: &impl Texts, _name: &str) -> Result<()> {
    let absolute = |file: &str| std::path::Path::new(file).is_absolute();
    each(value, absolute, || {
        "Name the file by its absolute path.".to_owned()
    })
}

pub(crate) fn between(value: &Option<usize>, name: &str, most: usize) -> Result<()> {
    let fits = value.is_none_or(|value| (1..=most).contains(&value));
    that(
        value,
        name,
        |_| fits,
        &format!("{name} must be between 1 and {most}"),
    )
}

pub(crate) fn up_to(value: &u32, name: &str, most: u32) -> Result<()> {
    that(
        value,
        name,
        |value| *value <= most,
        &format!("{name} is more than {most}"),
    )
}

pub(crate) fn not_zero(value: &(impl Default + PartialEq), name: &str) -> Result<()> {
    let zero = Default::default();
    that(
        value,
        name,
        |value| *value != zero,
        &format!("{name} must be nonzero"),
    )
}

pub(crate) fn conversation_key(value: &impl Texts, _name: &str) -> Result<()> {
    let key = |key: &str| crate::hex::hash_from_hex(key).is_some();
    each(value, key, || "Invalid conversation key.".to_owned())
}

pub(crate) fn hardware(value: &impl Texts, _name: &str) -> Result<()> {
    let known = |text: &str| crate::wake::hardware(text).is_some();
    each(value, known, || {
        "a hardware address is not valid".to_owned()
    })
}

pub(crate) fn ipv4(value: &impl Texts, _name: &str) -> Result<()> {
    let known = |text: &str| text.parse::<std::net::Ipv4Addr>().is_ok();
    each(value, known, || "a network address is not valid".to_owned())
}

pub(crate) fn user(value: &str, _name: &str) -> Result<()> {
    let letter = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
    let name = value.trim();
    if (3..=64).contains(&name.len()) && name.bytes().all(letter) {
        Ok(())
    } else {
        Err(Error::Refused(text!(
            "A user name has 3 to 64 letters, digits, hyphens or underscores."
        )))
    }
}

pub(crate) fn source(value: &impl Texts, name: &str) -> Result<()> {
    text(value, name, 200)?;
    each(
        value,
        |source| !source.trim().is_empty(),
        || "Name a meeting source.".to_owned(),
    )
}

/// The words that an agent gives to a tool.
pub(crate) fn arguments(value: &Vec<String>, _name: &str, tool: &str) -> Result<()> {
    let fits = |word: &str| word.len() <= MAX_COMMAND_BYTES / 2 && !word.contains('\0');
    if value.len() > MOST_ARGUMENTS || !value.texts().all(fits) {
        return invalid(format!(
            "The {tool} command has too many or too long words."
        ));
    }
    Ok(())
}

/// People who share a session.
pub(crate) fn people(value: &Vec<String>, name: &str) -> Result<()> {
    at_most(value, name, 64)?;
    let mut known = std::collections::BTreeSet::new();
    for person in value {
        if !known.insert(parse_id(person)?) {
            return invalid("shared participants must be unique");
        }
    }
    Ok(())
}
