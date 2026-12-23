use lopdf::{Document, Object};

use super::{
    dictionary_of,
    forget::{catalog, held_by, is_kind, remove_notes},
};

/// Takes every attached file out of a document, because nobody can look into them. Says whether there was one.
pub(crate) fn take_files(document: &mut Document) -> Result<bool, lopdf::Error> {
    // LibreOffice can put the whole text document beside its pages.
    let mut taken = document.trailer.remove(b"AdditionalStreams").is_some();
    if let Some(catalog) = catalog(document) {
        catalog.remove(b"Collection");
        taken |= catalog.remove(b"AF").is_some();
    }
    let listed =
        held_by(document, catalog, b"Names").and_then(|names| names.remove(b"EmbeddedFiles"));
    if let Some(listed) = listed.and_then(|listed| dictionary_of(document, &listed)) {
        taken |= ["Names", "Kids"].into_iter().any(|list| {
            let list = listed.get_deref(list.as_bytes(), document);
            list.and_then(Object::as_array)
                .is_ok_and(|list| !list.is_empty())
        });
    }
    for object in document.objects.values_mut() {
        let holder = match object {
            Object::Stream(stream) => &mut stream.dict,
            Object::Dictionary(holder)
                if holder.has(b"Subtype")
                    || holder.has_type(b"Page")
                    || holder.has_type(b"Catalog") =>
            {
                holder
            }
            // In other dictionaries this can be the name of something else, such as a font.
            _ => continue,
        };
        taken |= holder.remove(b"AF").is_some();
    }
    let pages: Vec<_> = document.page_iter().collect();
    for page in pages {
        let removed = remove_notes(document, page, |_, note| is_kind(note, b"FileAttachment"))?;
        taken |= removed.is_some();
    }
    Ok(taken)
}
