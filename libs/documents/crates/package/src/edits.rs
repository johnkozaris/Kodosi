use std::collections::{BTreeMap, BTreeSet};

use roxmltree::Document;

use crate::{
    Edit, PACKAGE_RELATIONSHIPS, Package, PackageError, Parts, Relation, Xml, appended, escape,
    folder_of, relations_of, rewrite, spliced, tag_name,
};

const CONTENT_TYPES: &str = "[Content_Types].xml";

/// The name and the attributes of a line in one of the package's lists.
type Entry = (&'static str, String);

/// What a save changes in a package. The package's lists of parts follow from it.
pub struct Edits<'a> {
    file: &'a [u8],
    pub package: Package<'a>,
    parts: Parts,
    types: Vec<Entry>,
    pictures: BTreeSet<&'static str>,
    relations: BTreeMap<String, Vec<(String, Option<Relation>)>>,
}

impl<'a> Edits<'a> {
    pub fn open(file: &'a [u8]) -> Result<Self, PackageError> {
        Ok(Self {
            file,
            package: Package::open(file)?,
            parts: Parts::new(),
            types: Vec::new(),
            pictures: BTreeSet::new(),
            relations: BTreeMap::new(),
        })
    }

    /// The part with the changes so far.
    pub fn text(&mut self, part: &str) -> Result<String, String> {
        if let Some(bytes) = self.parts.get(part).and_then(Option::as_ref) {
            return Ok(String::from_utf8_lossy(bytes).into_owned());
        }
        self.package
            .text(part)
            .ok_or_else(|| format!("the file has no {part}"))
    }

    pub fn put(&mut self, part: &str, bytes: impl Into<Vec<u8>>) {
        self.parts.insert(part.to_owned(), Some(bytes.into()));
    }

    /// Adds a part of a type that the package has to name.
    pub fn add(&mut self, part: &str, bytes: impl Into<Vec<u8>>, content_type: &str) {
        self.put(part, bytes);
        let named = format!(r#" PartName="/{part}" ContentType="{content_type}""#);
        self.types.push(("Override", named));
    }

    pub fn add_picture(&mut self, part: &str, bytes: &[u8], extension: &'static str) {
        self.put(part, bytes);
        self.pictures.insert(extension);
    }

    pub fn remove(&mut self, part: &str) {
        self.parts.insert(part.to_owned(), None);
        let relations = relations_of(part);
        if self.package.has(&relations) {
            self.parts.insert(relations, None);
        }
    }

    pub fn relate(&mut self, part: &str, id: &str, relation: Relation) {
        let relations = self.relations.entry(part.to_owned()).or_default();
        relations.push((id.to_owned(), Some(relation)));
    }

    pub fn unrelate(&mut self, part: &str, id: &str) {
        let relations = self.relations.entry(part.to_owned()).or_default();
        relations.push((id.to_owned(), None));
    }

    pub fn finish(mut self) -> Result<Option<Vec<u8>>, String> {
        for (part, changes) in std::mem::take(&mut self.relations) {
            let list = relations_of(&part);
            let xml = self
                .text(&list)
                .unwrap_or_else(|_| format!(r#"<Relationships xmlns="{PACKAGE_RELATIONSHIPS}"/>"#));
            let added: Vec<Entry> = changes
                .iter()
                .filter_map(|(id, relation)| Some(relationship(&part, id, relation.as_ref()?)))
                .collect();
            let gone = |node: Xml<'_, '_>| {
                changes
                    .iter()
                    .any(|(id, relation)| relation.is_none() && node.attribute("Id") == Some(id))
            };
            let xml = with_entries(&xml, &added, gone)?;
            self.put(&list, xml);
        }
        self.name_types()?;
        if self.parts.is_empty() {
            return Ok(None);
        }
        rewrite(self.file, &self.parts)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    fn name_types(&mut self) -> Result<(), String> {
        let removes = self.parts.values().any(Option::is_none);
        if self.types.is_empty() && self.pictures.is_empty() && !removes {
            return Ok(());
        }
        let xml = self.text(CONTENT_TYPES)?;
        let mut added = std::mem::take(&mut self.types);
        for extension in &self.pictures {
            if !xml.contains(&format!(r#"Extension="{extension}""#)) {
                let named = format!(r#" Extension="{extension}" ContentType="image/{extension}""#);
                added.push(("Default", named));
            }
        }
        let gone = |node: Xml<'_, '_>| {
            node.attribute("PartName")
                .and_then(|name| name.strip_prefix('/'))
                .is_some_and(|name| matches!(self.parts.get(name), Some(None)))
        };
        let xml = with_entries(&xml, &added, gone)?;
        self.put(CONTENT_TYPES, xml);
        Ok(())
    }
}

fn relationship(part: &str, id: &str, relation: &Relation) -> Entry {
    let Relation {
        kind,
        target,
        external,
    } = relation;
    let near = target
        .strip_prefix(folder_of(part))
        .and_then(|target| target.strip_prefix('/'));
    let (target, mode) = match near {
        _ if *external => (target.clone(), r#" TargetMode="External""#),
        Some(near) => (near.to_owned(), ""),
        None => (format!("/{target}"), ""),
    };
    let target = escape(&target);
    let named = format!(r#" Id="{id}" Type="{kind}" Target="{target}"{mode}"#);
    ("Relationship", named)
}

/// Another program can have given the list's own namespace a prefix, so an entry takes it from the list.
fn with_entries(
    xml: &str,
    added: &[Entry],
    gone: impl Fn(Xml<'_, '_>) -> bool,
) -> Result<String, String> {
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let prefix = tag_name(root)
        .rsplit_once(':')
        .map_or("", |(prefix, _)| prefix);
    let colon = if prefix.is_empty() { "" } else { ":" };
    let mut edits: Vec<Edit> = root
        .children()
        .filter(|node| node.is_element() && gone(*node))
        .map(|node| (node.range(), String::new()))
        .collect();
    if !added.is_empty() {
        let added = added
            .iter()
            .map(|(name, named)| format!("<{prefix}{colon}{name}{named}/>"))
            .collect();
        edits.push(appended(root, added));
    }
    Ok(spliced(xml, edits))
}
