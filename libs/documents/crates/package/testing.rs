//! What the tests of the Word, Excel and PowerPoint files share.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read as _},
};

use package::{Package, rewrite};
use roxmltree::Document;

pub fn part(file: &[u8], name: &str) -> String {
    Package::open(file).unwrap().text(name).unwrap()
}

/// The file with these parts in place of its own or beside them.
pub fn with(file: &[u8], parts: &[(&str, &str)]) -> Vec<u8> {
    let parts = parts
        .iter()
        .map(|(name, text)| ((*name).to_owned(), Some(text.as_bytes().to_vec())))
        .collect();
    rewrite(file, &parts).unwrap()
}

fn parts_of(file: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(file)).unwrap();
    let mut parts = BTreeMap::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        parts.insert(entry.name().unwrap().into_owned(), bytes);
    }
    parts
}

/// The parts that a save changed, added or took away. In the new file each relation has to lead to a part,
/// and each part has to have a type.
pub fn changed_parts(old: &[u8], new: &[u8]) -> Vec<String> {
    let (before, after) = (parts_of(old), parts_of(new));
    let mut package = Package::open(new).unwrap();
    for list in after.keys().filter(|name| name.ends_with(".rels")) {
        let owner = list.replacen("_rels/", "", 1);
        for (id, relation) in package.relations(owner.trim_suffix(".rels")) {
            let there = relation.external || after.contains_key(&relation.target);
            assert!(there, "{id} in {list} leads to {}", relation.target);
        }
    }
    let types = part(new, "[Content_Types].xml");
    let types = Document::parse(&types).unwrap();
    let listed = |attribute| -> BTreeSet<&str> {
        let entries = types.root_element().children();
        entries
            .filter_map(|node| node.attribute(attribute))
            .collect()
    };
    let (names, extensions) = (listed("PartName"), listed("Extension"));
    for name in &names {
        assert!(after.contains_key(&name[1..]), "{name} is listed");
    }
    for name in after.keys() {
        let extension = name.rsplit('.').next().unwrap_or_default();
        let typed = extensions.contains(extension) || names.contains(&*format!("/{name}"));
        assert!(typed, "{name} has no type");
    }
    let every: BTreeSet<_> = before.keys().chain(after.keys()).collect();
    every
        .into_iter()
        .filter(|name| before.get(*name) != after.get(*name))
        .cloned()
        .collect()
}
