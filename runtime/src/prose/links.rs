use super::*;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Target {
    Web(String),
    File(String),
    Words,
}

impl Target {
    fn bytes(&self) -> usize {
        match self {
            Self::Web(target) | Self::File(target) => target.len(),
            Self::Words => 0,
        }
    }

    pub(super) fn followed(self) -> Self {
        if self.bytes() > MOST_TARGET {
            Self::Words
        } else {
            self
        }
    }

    fn spent(self, room: &mut usize) -> Self {
        let target = self.followed();
        if target.bytes() > *room {
            return Self::Words;
        }
        *room -= target.bytes();
        target
    }
}

pub(super) fn found(mut run: Run, writer: &Writer<'_>, room: &mut usize) -> Vec<Run> {
    if run.link.is_some() || run.file.is_some() {
        return vec![run];
    }
    let text = std::mem::take(&mut run.text);
    let part = |range: Range<usize>| Run {
        text: text[range].to_owned(),
        ..run.clone()
    };
    let mut runs = Vec::new();
    let mut from = 0;
    for (range, target) in targets(&text, run.code, writer, room) {
        if range.start > from {
            runs.push(part(from..range.start));
        }
        from = range.end;
        let mut found = part(range);
        match target {
            Target::Web(address) => found.link = Some(address),
            Target::File(path) => found.file = Some(path),
            Target::Words => {}
        }
        runs.push(found);
    }
    if from < text.len() || runs.is_empty() {
        runs.push(part(from..text.len()));
    }
    runs
}

fn targets(
    text: &str,
    code: bool,
    writer: &Writer<'_>,
    room: &mut usize,
) -> Vec<(Range<usize>, Target)> {
    let session = match writer {
        Writer::Agent { folder, shown } => Some((*folder, shown.as_slice())),
        Writer::Person { .. } => None,
    };
    let mut targets = Vec::new();
    let mut before: Option<char> = None;
    let mut domain = None;
    let mut at = 0;
    while let Some(sign) = text[at..].chars().next() {
        let rest = &text[at..];
        let web = (!code)
            .then(|| address(text, at, before, &mut domain))
            .flatten()
            .map(|(length, scheme)| {
                let address = writer.written(&rest[..length]);
                (length, Target::Web(format!("{scheme}{address}")))
            });
        let starts = !before.is_some_and(|before| is_name(before) || "/:@".contains(before));
        let named = || {
            let (folder, _) = session?;
            let length = starts.then(|| path(rest)).flatten()?;
            let target = file(without_line(&rest[..length]), folder, false)?;
            Some((length, Target::File(target)))
        };
        let shown = || {
            let (_, shown) = session?;
            let (name, path) = shown
                .iter()
                .find(|(name, _)| starts && rest.strip_prefix(name).is_some_and(ends_name))?;
            Some((name.len(), Target::File((*path).to_owned())))
        };
        let length = match web.or_else(named).or_else(shown) {
            Some((length, target)) => {
                targets.push((at..at + length, target.spent(room)));
                length
            }
            None => sign.len_utf8(),
        };
        before = rest[..length].chars().next_back();
        at += length;
    }
    targets
}

pub(super) fn addresses(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut before: Option<char> = None;
    let mut domain = None;
    let mut at = 0;
    while let Some(sign) = text[at..].chars().next() {
        let web = address(text, at, before, &mut domain).map(|(length, _)| length);
        if let Some(length) = web {
            found.push(at..at + length);
        }
        let length = web.unwrap_or_else(|| sign.len_utf8());
        before = text[at..at + length].chars().next_back();
        at += length;
    }
    found
}

fn address(
    text: &str,
    at: usize,
    before: Option<char>,
    domain: &mut Option<Domain>,
) -> Option<(usize, &'static str)> {
    let rest = &text[at..];
    let (start, scheme) = match ["https://", "http://"]
        .into_iter()
        .find(|scheme| starts_as(rest, scheme))
    {
        Some(scheme) if !before.is_some_and(char::is_alphanumeric) => (scheme.len(), ""),
        Some(_) => return None,
        None => {
            let starts =
                before.is_none_or(|before| before.is_whitespace() || "*_~(".contains(before));
            if !starts || !rest.starts_with("www.") {
                return None;
            }
            let names = at + "www.".len();
            let read = match *domain {
                Some(read) if names < read.end => read,
                _ => *domain.insert(Domain::read(text, names)),
            };
            if !read.holds(names) {
                return None;
            }
            ("www.".len(), "http://")
        }
    };
    let mut end = rest
        .find(|sign: char| sign.is_whitespace() || "<>\"".contains(sign))
        .unwrap_or(rest.len());
    let opens = rest[..end].contains('(');
    while let Some(last) = rest[..end].chars().next_back() {
        let closes = last == ')' && !opens;
        if ".,;:!?'*_]".contains(last) || closes {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    (end > start).then_some((end, scheme))
}

#[derive(Clone, Copy)]
struct Domain {
    end: usize,
    ends: usize,
    dot: Option<usize>,
    last_clean: bool,
    before_clean: bool,
}

impl Domain {
    pub(super) fn read(text: &str, start: usize) -> Self {
        let rest = &text[start..];
        let end = start
            + rest
                .find(|sign: char| !(sign.is_alphanumeric() || "-_.".contains(sign)))
                .unwrap_or(rest.len());
        let names = text[start..end].trim_end_matches('.');
        let dot = names.rfind('.');
        let last = dot.map_or(names, |dot| &names[dot + 1..]);
        let before = dot.map_or("", |dot| {
            names[..dot].rsplit('.').next().unwrap_or_default()
        });
        Self {
            end,
            ends: start + names.len(),
            dot: dot.map(|dot| start + dot),
            last_clean: !last.contains('_'),
            before_clean: !before.contains('_'),
        }
    }

    fn holds(&self, start: usize) -> bool {
        self.ends > start
            && self.last_clean
            && (self.dot.is_none_or(|dot| dot < start) || self.before_clean)
    }
}

fn is_name(sign: char) -> bool {
    sign.is_alphanumeric() || "_.-".contains(sign)
}

fn ends_name(after: &str) -> bool {
    let mut signs = after.chars();
    match signs.next() {
        None => true,
        Some('.') => !signs.next().is_some_and(char::is_alphanumeric),
        Some(sign) => !is_name(sign) && sign != '/',
    }
}

fn path(text: &str) -> Option<usize> {
    let home = text.starts_with("~/");
    let mut end = if home {
        2
    } else {
        usize::from(text.starts_with('/'))
    };
    let mut names = 0;
    loop {
        let rest = &text[end..];
        let name = rest.find(|sign| !is_name(sign)).unwrap_or(rest.len());
        if name == 0 {
            break;
        }
        end += name;
        names += 1;
        let next = text[end..]
            .strip_prefix('/')
            .and_then(|rest| rest.chars().next());
        if next.is_some_and(is_name) {
            end += 1;
        } else {
            break;
        }
    }
    end = text[..end].trim_end_matches('.').len();
    if names < if home { 1 } else { 2 } || text[..end].ends_with('/') {
        return None;
    }
    for _ in 0..2 {
        let line = text[end..].strip_prefix(':').map_or(0, |rest| {
            rest.find(|sign: char| !sign.is_ascii_digit())
                .unwrap_or(rest.len())
        });
        if line == 0 {
            break;
        }
        end += 1 + line;
    }
    Some(end)
}

pub(super) fn without_line(path: &str) -> &str {
    let mut path = path;
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((start, line))
                if !line.is_empty() && line.chars().all(|sign| sign.is_ascii_digit()) =>
            {
                path = start;
            }
            _ => break,
        }
    }
    path
}

pub(super) fn file(path: &str, folder: Option<&str>, written: bool) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let rooted = ["/", "~/", "./", "../"]
        .iter()
        .any(|start| path.starts_with(start));
    if !written && !rooted && !path.rsplit('/').next().is_some_and(has_extension) {
        return None;
    }
    if path.starts_with("~/") {
        return Some(path.to_owned());
    }
    let whole = if Path::new(path).has_root() {
        Path::new(path).to_owned()
    } else {
        Path::new(folder?).join(path)
    };
    Some(crate::links::normal(&whole).to_string_lossy().into_owned())
}

pub(super) fn has_extension(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        extension.chars().all(|sign| sign.is_ascii_alphanumeric())
            && extension.chars().any(|sign| sign.is_ascii_alphabetic())
    })
}

pub(super) fn is_scheme(sign: char) -> bool {
    sign.is_ascii_alphanumeric() || "+.-".contains(sign)
}

pub(super) fn starts_as(text: &str, start: &str) -> bool {
    text.as_bytes()
        .get(..start.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(start.as_bytes()))
}
