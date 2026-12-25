//! What looks like a secret, in an address, a name or a text. The chat does not show it.

/// Whether an address carries a secret.
pub(super) fn private_address(url: &url::Url) -> bool {
    url.password().is_some()
        || url.query_pairs().any(|(key, _)| private_key(&key))
        || url.fragment().is_some_and(|fragment| {
            url::form_urlencoded::parse(fragment.as_bytes()).any(|(key, _)| private_key(&key))
        })
}

pub(super) fn web_source(address: &str) -> Option<url::Url> {
    if address.len() > 2048 || address.contains(char::is_whitespace) || address.contains('\\') {
        return None;
    }
    let url = url::Url::parse(address).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    (!private_address(&url)
        && crate::links::decide(address, Some("session host")).action
            == crate::links::LinkAction::Open)
        .then_some(url)
}

pub(super) fn private_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "cookie",
        "private_key",
        "signature",
        "credential",
        "session",
        "authorization",
        "api_key",
        "apikey",
        "api-key",
    ]
    .iter()
    .any(|part| key.contains(part))
        || matches!(key.as_str(), "key" | "sig" | "auth" | "code")
}

/// Whether a text looks like it holds a secret or data. `address` says so of a web address in it.
pub(super) fn private_text(text: &str, address: impl Fn(&str) -> bool) -> bool {
    text.lines().any(|line| {
        line.contains("-----BEGIN ")
            || line
                .split_once([':', '='])
                .is_some_and(|(key, _)| private_key(key.trim()))
    }) || text.split_whitespace().any(|word| {
        word.eq_ignore_ascii_case("bearer")
            || word.split_once(':').is_some_and(|(scheme, rest)| {
                scheme.eq_ignore_ascii_case("data") && rest.contains(',')
                    || (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
                        && address(word)
            })
            || word.len() > 160
                && word
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"+/=_-".contains(&c))
    })
}
