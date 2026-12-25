//! Files as a person knows them: by their name in the folder of the session, or from the home.

use super::state::Chat;
use crate::paths::Place;

pub(super) struct Places {
    folder: Option<String>,
    home: Option<String>,
}

impl Places {
    pub(super) fn of(chat: &Chat) -> Self {
        Self {
            folder: chat.facts().folder.clone(),
            home: chat.home().map(str::to_owned),
        }
    }

    fn home(&self) -> Option<Place<'_>> {
        Place::rooted(self.home.as_deref()?)
    }

    fn folder(&self) -> Option<Place<'_>> {
        Place::named(self.folder.as_deref()?, self.home().as_ref(), None)
    }

    /// The path in the folder, or with the separators that every app draws.
    pub(super) fn display_path(&self, path: &str) -> Option<String> {
        let folder = self.folder();
        let file = Place::named(path, self.home().as_ref(), None);
        let inner = file.as_ref().zip(folder.as_ref());
        let inner = inner.and_then(|(file, folder)| file.within(folder));
        if let Some(inner) = inner.filter(|inner| !inner.is_empty()) {
            return Some(inner.join("/"));
        }
        let place = Place::rooted(path).or(folder);
        (place.is_some_and(|place| place.on_windows()) && path.contains('\\'))
            .then(|| path.replace('\\', "/"))
    }

    /// A file in the folder goes by its name alone.
    pub(super) fn file(&self, path: &str) -> String {
        self.named(path, false)
    }

    /// The file with the folders that it is in.
    pub(super) fn whole(&self, path: &str) -> String {
        self.named(path, true)
    }

    fn named(&self, path: &str, whole: bool) -> String {
        let (home, folder) = (self.home(), self.folder());
        let place = Place::named(path, home.as_ref(), folder.as_ref());
        let Some(place) = place.filter(|_| !path.is_empty()) else {
            return path.to_owned();
        };
        if let Some(inner) = folder.and_then(|folder| place.within(&folder)) {
            let name = place.names.last().unwrap_or(&path);
            return if whole && !inner.is_empty() {
                inner.join("/")
            } else {
                (*name).to_owned()
            };
        }
        let separator = if path.contains('\\') { "\\" } else { "/" };
        let names = place.names.join(separator);
        match home.as_ref().and_then(|home| place.within(home)) {
            Some([]) => "~".to_owned(),
            Some(inner) => format!("~{separator}{}", inner.join(separator)),
            None if place.start.ends_with(['/', '\\']) => format!("{}{names}", place.start),
            None => format!("{}{separator}{names}", place.start),
        }
    }
}
