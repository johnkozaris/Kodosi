mod edits;
mod markdown;
mod pieces;
mod xml;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Cursor, Read as _, Write as _},
};

pub use edits::Edits;
pub use markdown::spans;
pub use pieces::Pieces;
pub use xml::{
    Edit, Xml, appended, attributes_but, child, children, escape, namespaces_of, read_piece,
    relation_id, spliced, standalone, tag_name, text_in, xml_of,
};

use zip::{CompressionMethod, ExtraField, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MOST_ENTRIES: usize = 16 * 1024;
const MOST_UNPACKED: u64 = 512 * 1024 * 1024;
const MOST_RATIO: u64 = 1000;
const RATIO_FROM: u64 = 1024 * 1024;

const TIME_IN_LOCAL_HEADER: usize = 10;
const NAME_LENGTH_IN_LOCAL_HEADER: usize = 26;
const EXTRA_LENGTH_IN_LOCAL_HEADER: usize = 28;
const NAME_IN_LOCAL_HEADER: usize = 30;
const TIME_IN_CENTRAL_HEADER: usize = 12;
const TIME_BYTES: usize = 4;
const EXTRA_FIELD_HEADER_BYTES: usize = 4;
const EXTENDED_TIMESTAMP: u16 = 0x5455;
const UNREAD_EXTRA_FIELD: u16 = 0xffff;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PackageError {
    #[error("The file is not a package: {0}")]
    Broken(String),
    #[error("The file is not safe to open: {0}")]
    Unsafe(String),
}

fn broken(error: impl std::fmt::Display) -> PackageError {
    PackageError::Broken(error.to_string())
}

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && name.split('/').all(|part| part != "..")
}

fn u16_at(file: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(file.get(at..at + 2)?.try_into().ok()?))
}

/// Word, `SharePoint` and Hancell write local headers that the `zip` crate rejects.
fn without_local_time(file: &[u8], local: usize, central: usize, copy: &mut Option<Vec<u8>>) {
    let time = local + TIME_IN_LOCAL_HEADER..local + TIME_IN_LOCAL_HEADER + TIME_BYTES;
    let central_time =
        central + TIME_IN_CENTRAL_HEADER..central + TIME_IN_CENTRAL_HEADER + TIME_BYTES;
    if let (Some(local_time), Some(central_time)) = (file.get(time.clone()), file.get(central_time))
        && local_time != central_time
    {
        copy.get_or_insert_with(|| file.to_vec())[time].copy_from_slice(central_time);
    }
    let (Some(name), Some(extra)) = (
        u16_at(file, local + NAME_LENGTH_IN_LOCAL_HEADER),
        u16_at(file, local + EXTRA_LENGTH_IN_LOCAL_HEADER),
    ) else {
        return;
    };
    let mut at = local + NAME_IN_LOCAL_HEADER + usize::from(name);
    let end = at + usize::from(extra);
    while at + EXTRA_FIELD_HEADER_BYTES <= end
        && let (Some(field), Some(length)) = (u16_at(file, at), u16_at(file, at + 2))
    {
        if field == EXTENDED_TIMESTAMP {
            copy.get_or_insert_with(|| file.to_vec())[at..at + 2]
                .copy_from_slice(&UNREAD_EXTRA_FIELD.to_le_bytes());
        }
        at += EXTRA_FIELD_HEADER_BYTES + usize::from(length);
    }
}

pub struct Package<'a> {
    archive: ZipArchive<Cursor<&'a [u8]>>,
}

impl<'a> Package<'a> {
    pub fn open(file: &'a [u8]) -> Result<Self, PackageError> {
        let mut archive = ZipArchive::new(Cursor::new(file)).map_err(broken)?;
        if archive.len() > MOST_ENTRIES {
            return Err(PackageError::Unsafe("too many entries".to_owned()));
        }
        let mut start = archive.central_directory_start();
        let mut unpacked = 0_u64;
        let mut folded = HashSet::with_capacity(archive.len());
        for index in 0..archive.len() {
            let entry = archive.by_index_raw(index).map_err(broken)?;
            let name = entry.name().map_err(broken)?;
            if !safe_name(&name) {
                return Err(PackageError::Unsafe(format!("the entry name {name}")));
            }
            if entry
                .extra_data_fields()
                .any(|field| matches!(field, ExtraField::UnicodePath(_)))
            {
                return Err(PackageError::Unsafe(format!("a second name of {name}")));
            }
            if !folded.insert(name.to_ascii_lowercase()) {
                return Err(PackageError::Unsafe(format!("two entries named {name}")));
            }
            unpacked = unpacked.saturating_add(entry.size());
            if unpacked > MOST_UNPACKED {
                return Err(PackageError::Unsafe("too much unpacked data".to_owned()));
            }
            if entry.size() > RATIO_FROM
                && entry.size() / entry.compressed_size().max(1) > MOST_RATIO
            {
                return Err(PackageError::Unsafe(format!("the ratio of {name}")));
            }
            start = start.min(entry.header_start());
        }
        if start != 0 {
            return Err(PackageError::Unsafe("data before the package".to_owned()));
        }
        // Most extended timestamps are valid. Only copy a file if its headers failed validation.
        if let Err(error) = archive.validate_header_consistency() {
            let mut copy = None;
            for index in 0..archive.len() {
                let entry = archive.by_index_data(index).map_err(broken)?;
                let local = usize::try_from(entry.header_start()).map_err(broken)?;
                let central = usize::try_from(entry.central_header_start()).map_err(broken)?;
                without_local_time(file, local, central, &mut copy);
            }
            let copy = copy.ok_or_else(|| PackageError::Unsafe(error.to_string()))?;
            ZipArchive::new(Cursor::new(copy))
                .and_then(|mut copy| copy.validate_header_consistency())
                .map_err(|error| PackageError::Unsafe(error.to_string()))?;
        }
        Ok(Self { archive })
    }

    pub fn has(&self, name: &str) -> bool {
        self.archive.index_for_name(name).is_some()
    }

    pub fn bytes(&mut self, name: &str) -> Option<Vec<u8>> {
        let entry = self.archive.by_name(name).ok()?;
        let mut bytes = Vec::with_capacity(usize::try_from(entry.size()).unwrap_or(0));
        entry.take(MOST_UNPACKED).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }

    pub fn text(&mut self, name: &str) -> Option<String> {
        String::from_utf8(self.bytes(name)?).ok()
    }

    pub fn relations(&mut self, part: &str) -> HashMap<String, Relation> {
        let Some(text) = self.text(&relations_of(part)) else {
            return HashMap::new();
        };
        let Ok(rels) = roxmltree::Document::parse(&text) else {
            return HashMap::new();
        };
        rels.root_element()
            .children()
            .filter(|node| node.has_tag_name((PACKAGE_RELATIONSHIPS, "Relationship")))
            .filter_map(|node| {
                let external = node.attribute("TargetMode") == Some("External");
                let target = node.attribute("Target")?;
                Some((
                    node.attribute("Id")?.to_owned(),
                    Relation {
                        kind: node.attribute("Type")?.to_owned(),
                        target: if external {
                            target.to_owned()
                        } else {
                            join_part(folder_of(part), target)
                        },
                        external,
                    },
                ))
            })
            .collect()
    }
}

pub const PACKAGE_RELATIONSHIPS: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships";
pub const RELATIONSHIPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const STRICT_RELATIONSHIPS: &str =
    "http://purl.oclc.org/ooxml/officeDocument/relationships";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    pub kind: String,
    pub target: String,
    pub external: bool,
}

pub(crate) fn folder_of(part: &str) -> &str {
    part.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The part that lists what another part relates to.
pub(crate) fn relations_of(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((folder, file)) => format!("{folder}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

fn join_part(folder: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        folder.split('/').filter(|part| !part.is_empty()).collect()
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

pub type Parts = BTreeMap<String, Option<Vec<u8>>>;

pub fn rewrite(file: &[u8], parts: &Parts) -> Result<Vec<u8>, PackageError> {
    let mut archive = ZipArchive::new(Cursor::new(file)).map_err(broken)?;
    let mut writer = ZipWriter::new(Cursor::new(Vec::with_capacity(file.len())));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(broken)?;
        let part = parts.get_key_value(entry.name().map_err(broken)?.as_ref());
        match part {
            None => writer.raw_copy_file(entry).map_err(broken)?,
            Some((_, None)) => {}
            Some((name, Some(bytes))) => {
                writer.start_file(name, options).map_err(broken)?;
                writer.write_all(bytes).map_err(broken)?;
            }
        }
    }
    for (name, bytes) in parts {
        if let Some(bytes) = bytes
            && archive.index_for_name(name).is_none()
        {
            writer.start_file(name, options).map_err(broken)?;
            writer.write_all(bytes).map_err(broken)?;
        }
    }
    Ok(writer.finish().map_err(broken)?.into_inner())
}

pub fn create<N: AsRef<str>, B: AsRef<[u8]>>(
    parts: impl IntoIterator<Item = (N, B)>,
) -> Result<Vec<u8>, PackageError> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, bytes) in parts {
        writer.start_file(name.as_ref(), options).map_err(broken)?;
        writer.write_all(bytes.as_ref()).map_err(broken)?;
    }
    Ok(writer.finish().map_err(broken)?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replaced(file: &[u8], from: &[u8; 5], to: &[u8; 5], only_last: bool) -> Vec<u8> {
        let mut file = file.to_vec();
        for at in (0..file.len() - 5).rev() {
            if file[at..at + 5] == *from {
                file[at..at + 5].copy_from_slice(to);
                if only_last {
                    break;
                }
            }
        }
        file
    }

    #[test]
    fn replacing_an_entry_named_in_cp437_does_not_leave_the_old_contents_in_the_file() {
        let original = create([("a.xml", "before")]).unwrap();
        let mut file = replaced(&original, b"a.xml", b"\x82.xml", false);
        file[TIME_IN_LOCAL_HEADER] ^= 1;
        let mut package = Package::open(&file).unwrap();
        assert!(package.has("é.xml"));
        assert_eq!(package.text("é.xml").as_deref(), Some("before"));
        let edits = Parts::from([("é.xml".to_owned(), Some(b"after".to_vec()))]);
        let saved = rewrite(&file, &edits).unwrap();
        let mut package = Package::open(&saved).unwrap();
        assert_eq!(package.archive.len(), 1);
        assert_eq!(package.text("é.xml").as_deref(), Some("after"));
    }

    #[test]
    fn a_package_that_is_unsafe_or_that_another_program_reads_otherwise_is_refused() {
        let file = create([("a.xml", "<a/>"), ("b.xml", "<b/>")]).unwrap();
        assert!(Package::open(&file).is_ok());
        let mut counted = Cursor::new(b"MZ".to_vec());
        counted.set_position(2);
        let mut counted = ZipWriter::new(counted);
        counted
            .start_file("a.xml", SimpleFileOptions::default())
            .unwrap();
        // Info-ZIP's second name of an entry, with the checksum of the first one.
        let second = [
            &[1][..],
            &0xec28_709c_u32.to_le_bytes(),
            "aä.xml".as_bytes(),
        ]
        .concat();
        let mut options = zip::write::FullFileOptions::default();
        options.add_extra_field(0x7075, second, false).unwrap();
        let mut named_twice = ZipWriter::new(Cursor::new(Vec::new()));
        named_twice.start_file("a.xml", options).unwrap();
        let mut hidden = create([("a.xml", ""), ("c.xml", ""), ("b.xml", "")]).unwrap();
        let end = hidden.len() - 22;
        hidden[end + 8..end + 12].copy_from_slice(&[2, 0, 2, 0]);
        for (case, file) in [
            ("a name outside", create([("../evil", "x")]).unwrap()),
            (
                "a bomb",
                create([("big", vec![0; 2 * 1024 * 1024])]).unwrap(),
            ),
            (
                "one name for two",
                replaced(&file, b"b.xml", b"a.xml", false),
            ),
            (
                "another local name",
                replaced(&file, b"b.xml", b"c.xml", true),
            ),
            ("a second name", named_twice.finish().unwrap().into_inner()),
            (
                "names that differ in case",
                create([("a.xml", ""), ("A.xml", "")]).unwrap(),
            ),
            ("data in front", [b"MZ".as_slice(), &file].concat()),
            (
                "data in front that the offsets count",
                counted.finish().unwrap().into_inner(),
            ),
            ("an entry that the end does not count", hidden),
        ] {
            assert!(
                matches!(Package::open(&file), Err(PackageError::Unsafe(_))),
                "{case}"
            );
        }
    }

    #[test]
    fn a_new_part_is_listed_under_the_prefix_that_the_file_uses() {
        // Python's ElementTree writes the lists like this.
        let list = |name: &str, namespace: &str| format!(r#"<n:{name} xmlns:n="{namespace}"/>"#);
        let types = "http://schemas.openxmlformats.org/package/2006/content-types";
        let file = create([
            ("[Content_Types].xml", list("Types", types)),
            (
                "word/_rels/document.xml.rels",
                list("Relationships", PACKAGE_RELATIONSHIPS),
            ),
        ])
        .unwrap();
        let mut edits = Edits::open(&file).unwrap();
        edits.add("word/new.xml", "<new/>", "text/xml");
        let relation = Relation {
            kind: "part".to_owned(),
            target: "word/new.xml".to_owned(),
            external: false,
        };
        edits.relate("word/document.xml", "r1", relation.clone());
        let saved = edits.finish().unwrap().unwrap();
        let mut package = Package::open(&saved).unwrap();
        assert_eq!(package.relations("word/document.xml")["r1"], relation);
        let types = package.text("[Content_Types].xml").unwrap();
        assert!(
            types.contains(r#"<n:Override PartName="/word/new.xml""#),
            "{types}"
        );
    }
}
