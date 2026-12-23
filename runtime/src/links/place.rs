//! A path as text, on this computer or on another one that can run Windows.

const SEPARATORS: [char; 2] = ['/', '\\'];

#[derive(Clone)]
pub(crate) struct Place<'a> {
    pub(crate) start: &'a str,
    pub(crate) names: Vec<&'a str>,
}

impl<'a> Place<'a> {
    /// `None` when the path does not say where it starts.
    pub(crate) fn rooted(path: &'a str) -> Option<Self> {
        let bytes = path.as_bytes();
        let start = if path.starts_with(SEPARATORS) {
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
            Some(rest) if rest.is_empty() || rest.starts_with(SEPARATORS) => {
                Some(home?.clone().along(rest))
            }
            _ => Self::rooted(path).or_else(|| Some(folder?.clone().along(path))),
        }
    }

    fn along(mut self, path: &'a str) -> Self {
        for name in path.split(SEPARATORS) {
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
}
