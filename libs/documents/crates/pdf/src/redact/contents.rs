use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId, text_string};
use unicode_normalization::UnicodeNormalization as _;

use super::forget::{catalog, held_by};
use crate::read::text_of;

const HIDDEN: &str = "█";

/// Where each name in the document leads.
fn places(document: &Document) -> HashMap<Vec<u8>, Object> {
    let mut places = HashMap::new();
    let mut add = |name: &[u8], place: &Object| {
        let place = match document.dereference(place).ok()?.1 {
            Object::Dictionary(place) => place.get_deref(b"D", document).ok()?,
            place => place,
        };
        places.insert(name.to_vec(), Object::Array(place.as_array().ok()?.clone()))
    };
    let Ok(catalog) = document.catalog() else {
        return places;
    };
    if let Ok(listed) = document.get_dict_in_dict(catalog, b"Dests") {
        for (name, place) in listed.iter() {
            add(name, place);
        }
    }
    let tree = document
        .get_dict_in_dict(catalog, b"Names")
        .and_then(|names| document.get_dict_in_dict(names, b"Dests"));
    let mut nodes: Vec<_> = tree.into_iter().collect();
    let mut seen = HashSet::new();
    while let Some(node) = nodes.pop() {
        let listed = |list: &[u8]| node.get_deref(list, document).and_then(Object::as_array);
        for [name, place] in listed(b"Names").map_or(&[][..], |names| names.as_chunks().0) {
            if let Ok(name) = name.as_str() {
                add(name, place);
            }
        }
        for kid in listed(b"Kids").into_iter().flatten() {
            if let Ok(id) = kid.as_reference()
                && seen.insert(id)
            {
                nodes.extend(document.get_dictionary(id));
            }
        }
    }
    places
}

/// Puts each place itself where its name stands, because a name can repeat a heading.
pub(super) fn forget_names(document: &mut Document) {
    let places = places(document);
    let apart: HashMap<_, _> = document
        .objects
        .iter()
        .filter_map(|(id, object)| match object {
            Object::Name(name) | Object::String(name, _) => Some((*id, name.clone())),
            _ => None,
        })
        .collect();
    document.traverse_objects(|object| {
        let Object::Dictionary(holder) = object else {
            return;
        };
        let kind = holder.get(b"S").and_then(Object::as_name);
        let place: &[u8] = match kind {
            Ok(b"GoTo") => b"D",
            _ => b"Dest",
        };
        let name = match holder.get(place) {
            Ok(Object::Name(name) | Object::String(name, _)) => Some(name),
            // A name can also stand in an object of its own.
            Ok(Object::Reference(id)) => apart.get(id),
            _ => None,
        };
        if let Some(name) = name {
            match places.get(name).cloned() {
                Some(known) => holder.set(place, known),
                None => drop(holder.remove(place)),
            }
        }
        // A way into the structure of a tagged file would keep all of it, with its words.
        if place == b"D" {
            holder.remove(b"SD");
        } else if holder.has(b"Title") {
            holder.remove(b"SE");
        }
    });
    if let Some(names) = held_by(document, catalog, b"Names") {
        names.remove(b"Dests");
    }
    if let Some(catalog) = catalog(document) {
        catalog.remove(b"Dests");
    }
}

/// The letters and digits of a text, each in its plainest form. A program can cut a word anywhere, so a gap
/// only says where a word can start and end.
struct Letters {
    all: String,
    gaps: Vec<usize>,
}

/// Chinese and Japanese have no gaps between words, and Korean puts endings on them.
fn stands_alone(letter: char) -> bool {
    matches!(letter, '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{9fff}' | '\u{20000}'..='\u{3ffff}')
}

impl Letters {
    fn of(text: &str) -> Self {
        let mut all = String::new();
        let mut gaps = vec![0];
        let mut before = ' ';
        for letter in text.nfkd().flat_map(char::to_uppercase) {
            if !letter.is_alphanumeric() || stands_alone(letter) || stands_alone(before) {
                gaps.push(all.len());
            }
            if letter.is_alphanumeric() {
                all.push(letter);
            }
            before = letter;
        }
        gaps.push(all.len());
        Self { all, gaps }
    }

    /// What nobody can read on a page counts as not shown.
    fn on_page(document: &Document, index: usize) -> Self {
        let number = u32::try_from(index + 1).unwrap_or_default();
        let parts = document.extract_text_chunks(&[number]);
        Self::of(&parts.into_iter().flatten().collect::<String>())
    }

    fn show(&self, words: &str) -> bool {
        let words = Self::of(words).all;
        let is_gap = |at: usize| self.gaps.binary_search(&at).is_ok();
        let mut found = self.all.match_indices(&words);
        found.any(|(at, _)| is_gap(at) && is_gap(at + words.len()))
    }
}

struct Entry {
    id: ObjectId,
    title: String,
    page: Option<ObjectId>,
}

fn entries(document: &Document) -> Vec<Entry> {
    let ways = |entry: &Dictionary| {
        ["First", "Last", "Next", "Prev"]
            .map(|way| entry.get(way.as_bytes()).and_then(Object::as_reference))
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
    };
    let contents = document
        .catalog()
        .and_then(|catalog| document.get_dict_in_dict(catalog, b"Outlines"));
    let mut next = contents.map(ways).unwrap_or_default();
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    while let Some(id) = next.pop() {
        let Ok(entry) = document.get_dictionary(id) else {
            continue;
        };
        if !seen.insert(id) {
            continue;
        }
        next.extend(ways(entry));
        let place = entry.get_deref(b"Dest", document).or_else(|_| {
            let action = document.get_dict_in_dict(entry, b"A")?;
            action.get_deref(b"D", document)
        });
        let page = place.and_then(Object::as_array).ok();
        if let Some(title) = entry.get_deref(b"Title", document).ok().and_then(text_of) {
            entries.push(Entry {
                id,
                title,
                page: page.and_then(|place| place.first()?.as_reference().ok()),
            });
        }
    }
    entries
}

/// What the pages no longer show, the table of contents no longer says. The words of a heading can still
/// stand elsewhere, so an entry that leads to the redacted page stays only if that page shows it as a whole.
pub(super) fn forget_titles(document: &mut Document, page: ObjectId) {
    let entries = entries(document);
    if entries.is_empty() {
        return;
    }
    let is_gap = |letter: char| !letter.is_alphanumeric();
    let (here, elsewhere): (Vec<_>, Vec<_>) =
        entries.iter().partition(|entry| entry.page == Some(page));
    let mut unseen: HashSet<_> = elsewhere
        .iter()
        .flat_map(|entry| entry.title.split(is_gap))
        .filter(|word| !word.is_empty())
        .collect();
    let mut hidden: Vec<(ObjectId, String)> = Vec::new();
    // Most titles stand on the page that they lead to, so the other pages often need no reading.
    let led: HashSet<_> = entries.iter().filter_map(|entry| entry.page).collect();
    let mut pages: Vec<_> = document.page_iter().enumerate().collect();
    pages.sort_by_key(|(_, id)| !led.contains(id));
    for (index, id) in pages {
        let headings = if id == page { &here[..] } else { &[] };
        if unseen.is_empty() && headings.is_empty() {
            continue;
        }
        let letters = Letters::on_page(document, index);
        unseen.retain(|word| !letters.show(word));
        let gone = headings.iter().filter(|entry| !letters.show(&entry.title));
        hidden.extend(gone.map(|entry| (entry.id, HIDDEN.to_owned())));
    }
    for entry in elsewhere {
        let parts = entry.title.split_inclusive(is_gap).map(|part| {
            let word = part.trim_end_matches(is_gap);
            let shown = if unseen.contains(word) { HIDDEN } else { word };
            [shown, &part[word.len()..]]
        });
        let title: String = parts.flatten().collect();
        if title != entry.title {
            hidden.push((entry.id, title));
        }
    }
    for (id, title) in hidden {
        if let Ok(entry) = document.get_dictionary_mut(id) {
            entry.set("Title", text_string(&title));
        }
    }
}
