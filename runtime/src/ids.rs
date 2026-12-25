//! The IDs of sessions, people, projects and requests as text, and how a person or an agent refers
//! to one.

use uuid::Uuid;

use crate::{Error, Result};

pub fn parse_id(value: &str) -> Result<Uuid> {
    let id = Uuid::parse_str(value).map_err(|_| Error::Invalid("expected a UUID".to_owned()))?;
    if id.is_nil() || id.hyphenated().to_string() != value {
        return Err(Error::Invalid(
            "expected a canonical lowercase nonzero UUID".to_owned(),
        ));
    }
    Ok(id)
}

pub fn short_id(id: &str) -> &str {
    id.get(id.len().saturating_sub(6)..).unwrap_or(id)
}

#[cfg(feature = "host")]
pub fn refers_to(reference: &str, id: &str, name: &str) -> bool {
    !reference.is_empty()
        && (id == reference
            || (reference.len() >= 4 && id.ends_with(reference))
            || name.to_lowercase() == reference.to_lowercase())
}

#[cfg(feature = "host")]
pub fn referred<'a>(
    reference: &str,
    entries: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<&'a str> {
    let matching = entries
        .into_iter()
        .filter(|(id, name)| refers_to(reference, id, name))
        .collect::<Vec<_>>();
    let exact = matching
        .iter()
        .filter(|(id, name)| *id == reference || *name == reference)
        .map(|(id, _)| *id)
        .collect::<Vec<_>>();
    if exact.len() == 1 {
        exact
    } else {
        matching.into_iter().map(|(id, _)| id).collect()
    }
}
