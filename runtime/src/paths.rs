//! A path as words. It can come from another computer, with the signs of its system.

pub(crate) const MOST_PATH: usize = 4096;
const SIGNS: [char; 2] = ['/', '\\'];

/// Says where it starts, on any system.
pub(crate) fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
        || path.starts_with(r"\\")
        || matches!(path.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
}

/// Begins like nothing but a path, as people and agents write one.
pub(crate) fn begins_a_path(text: &str) -> bool {
    ["/", "~/", "./", "../"]
        .iter()
        .any(|start| text.starts_with(start))
}

/// Takes no step up.
pub(crate) fn is_straight(path: &str) -> bool {
    path.split(SIGNS).all(|name| name != "..")
}

/// Names a folder of some computer.
pub(crate) fn is_folder(path: &str) -> bool {
    path.len() <= MOST_PATH && !path.chars().any(char::is_control) && is_absolute(path)
}

/// The last name in a path. The root goes by its path.
pub(crate) fn name(path: &str) -> &str {
    let signs: &[char] = if path.starts_with('/') {
        &['/']
    } else {
        &SIGNS
    };
    let mut names = path.rsplit(signs);
    names.find(|name| !name.is_empty()).unwrap_or(path)
}

/// Where a path leads, name by name.
#[derive(Clone)]
pub(crate) struct Place<'a> {
    pub(crate) start: &'a str,
    pub(crate) names: Vec<&'a str>,
}

impl<'a> Place<'a> {
    /// `None` when the path does not say where it starts.
    pub(crate) fn rooted(path: &'a str) -> Option<Self> {
        let bytes = path.as_bytes();
        let start = if path.starts_with(SIGNS) {
            1 + usize::from(path.starts_with(r"\\"))
        } else if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            2
        } else {
            return None;
        };
        let (start, rest) = path.split_at(start);
        let names = Vec::new();
        Some(Self { start, names }.along(rest))
    }

    /// The place that a path names, which can start at this home or in this folder.
    pub(crate) fn named(path: &'a str, home: Option<&Self>, folder: Option<&Self>) -> Option<Self> {
        match path.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with(SIGNS) => {
                Some(home?.clone().along(rest))
            }
            _ => Self::rooted(path).or_else(|| Some(folder?.clone().along(path))),
        }
    }

    fn along(mut self, path: &'a str) -> Self {
        for name in path.split(SIGNS) {
            match name {
                "" | "." => {}
                ".." => {
                    self.names.pop();
                }
                name => self.names.push(name),
            }
        }
        self
    }

    pub(crate) fn on_windows(&self) -> bool {
        self.start != "/"
    }

    /// The names from the folder on, if it is in there.
    pub(crate) fn within(&self, folder: &Place<'_>) -> Option<&[&'a str]> {
        let same = |one: &str, other: &str| {
            one == other || self.on_windows() && one.to_lowercase() == other.to_lowercase()
        };
        let (outer, inner) = self.names.split_at_checked(folder.names.len())?;
        let mut names = outer.iter().zip(&folder.names);
        (same(self.start, folder.start) && names.all(|(name, folder)| same(name, folder)))
            .then_some(inner)
    }

    /// The way from the folder to here, with the separators that every app draws.
    pub(crate) fn way_from(&self, folder: &Place<'_>) -> Option<String> {
        let names = self.within(folder).filter(|names| !names.is_empty())?;
        Some(names.join("/"))
    }
}
