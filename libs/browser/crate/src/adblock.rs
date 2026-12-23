pub const MOST_EXCLUDED_HOSTS: usize = 256;
const MOST_HOST_BYTES: usize = 253;

pub fn page_host(url: &str) -> Option<String> {
    let rest = strip_scheme(url)?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    let host = if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        let after = &host_port[end + 1..];
        if !after.is_empty() && !after.strip_prefix(':').is_some_and(all_ascii_digits) {
            return None;
        }
        &host_port[..=end]
    } else if let Some((host, port)) = host_port.split_once(':') {
        if !port.is_empty() && !all_ascii_digits(port) {
            return None;
        }
        host
    } else {
        host_port
    };
    normalize_host(host)
}

pub fn normalize_host(input: &str) -> Option<String> {
    let trimmed = input.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > MOST_HOST_BYTES {
        return None;
    }
    let lowered = trimmed.to_ascii_lowercase();
    if let Some(inner) = lowered.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        if inner.is_empty()
            || !inner
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b':' || byte == b'.')
        {
            return None;
        }
        return Some(lowered);
    }
    if lowered.starts_with('.') || lowered.contains("..") {
        return None;
    }
    if !lowered
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
    {
        return None;
    }
    Some(lowered)
}

pub fn normalize_hosts(hosts: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut normalized: Vec<String> = hosts
        .into_iter()
        .filter_map(|host| normalize_host(&host))
        .collect();
    normalized.sort();
    normalized.dedup();
    normalized.truncate(MOST_EXCLUDED_HOSTS);
    normalized
}

fn strip_scheme(url: &str) -> Option<&str> {
    if url
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
    {
        url.get(8..)
    } else if url
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
    {
        url.get(7..)
    } else {
        None
    }
}

fn all_ascii_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}
