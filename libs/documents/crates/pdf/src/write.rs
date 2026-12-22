use std::{borrow::Cow, collections::BTreeSet};

use document::Unwritable;
use lopdf::{
    Dictionary, Document, IncrementalDocument, Object, ObjectId, StringFormat, text_string,
};

use crate::{
    model::{Model, Note, Page},
    read::{inherited, note_id, page_id},
};

fn failed(error: impl std::fmt::Display) -> Unwritable {
    Unwritable(error.to_string())
}

fn object_id(id: &str) -> Option<ObjectId> {
    let (number, generation) = id.split_once('-')?;
    Some((number.parse().ok()?, generation.parse().ok()?))
}

fn color_parts(color: &str) -> Option<Vec<Object>> {
    let value = u32::from_str_radix(color, 16).ok()?;
    let part = |shift: u32| {
        let byte = u8::try_from((value >> shift) & 0xff).unwrap_or(0);
        Object::Real(f64::from(byte) / 255.0)
    };
    Some(vec![part(16), part(8), part(0)])
}

fn note_dictionary(note: &Note, page: ObjectId) -> Dictionary {
    let [left, bottom, right, top] = note.rect;
    let mut annotation = Dictionary::new();
    annotation.set("Type", Object::Name(b"Annot".to_vec()));
    annotation.set("Subtype", Object::Name(note.kind.clone().into_bytes()));
    annotation.set("Rect", Object::Array(note.rect.map(Object::Real).into()));
    annotation.set("Contents", text_string(&note.text));
    annotation.set("T", text_string(&note.author));
    annotation.set("P", Object::Reference(page));
    annotation.set("F", Object::Integer(4));
    if let Some(parts) = note.color.as_deref().and_then(color_parts) {
        annotation.set("C", Object::Array(parts));
    }
    match note.kind.as_str() {
        "Highlight" | "Underline" | "StrikeOut" => {
            annotation.set(
                "QuadPoints",
                Object::Array(
                    [left, top, right, top, left, bottom, right, bottom]
                        .map(Object::Real)
                        .into(),
                ),
            );
        }
        "FreeText" => {
            annotation.set(
                "DA",
                Object::String(b"0 0 0 rg /Helv 12 Tf".to_vec(), StringFormat::Literal),
            );
        }
        _ => {}
    }
    annotation
}

fn edited(update: &mut IncrementalDocument, id: ObjectId) -> Result<&mut Dictionary, lopdf::Error> {
    update.opt_clone_object_to_new_document(id)?;
    update.new_document.get_dictionary_mut(id)
}

fn page_annotations(
    update: &mut IncrementalDocument,
    page: ObjectId,
) -> Result<&mut Vec<Object>, lopdf::Error> {
    let reference = edited(update, page)?
        .get(b"Annots")
        .and_then(Object::as_reference)
        .ok();
    if let Some(reference) = reference {
        update.opt_clone_object_to_new_document(reference)?;
        return update
            .new_document
            .get_object_mut(reference)?
            .as_array_mut();
    }
    let dictionary = update.new_document.get_dictionary_mut(page)?;
    if !dictionary.has(b"Annots") {
        dictionary.set("Annots", Object::Array(Vec::new()));
    }
    dictionary.get_mut(b"Annots")?.as_array_mut()
}

fn save_notes(model: &Model, update: &mut IncrementalDocument) -> Result<(), lopdf::Error> {
    let changed = model
        .file_notes
        .iter()
        .filter(|(id, note)| model.notes.get(*id) != Some(*note))
        .map(|(_, note)| &note.page)
        .collect::<BTreeSet<_>>();
    for source in changed {
        let page =
            object_id(source).ok_or_else(|| lopdf::Error::Syntax("a note has no page".into()))?;
        // Direct annotations are identified by their original index, including any
        // form fields. Walk the unmodified array once, before deletions shift it.
        let original = std::mem::take(page_annotations(update, page)?);
        let mut kept = Vec::with_capacity(original.len());
        for (index, mut annotation) in original.into_iter().enumerate() {
            let id = note_id(page, index, &annotation);
            let Some(old) = model.file_notes.get(&id).filter(|n| n.page == *source) else {
                kept.push(annotation);
                continue;
            };
            let Some(note) = model.notes.get(&id) else {
                continue;
            };
            if old != note {
                let target = object_id(&note.page)
                    .ok_or_else(|| lopdf::Error::Syntax("a note has no page".into()))?;
                let dictionary = match annotation.as_reference() {
                    Ok(id) => edited(update, id)?,
                    Err(_) => annotation.as_dict_mut()?,
                };
                for (key, value) in note_dictionary(note, target) {
                    dictionary.set(key, value);
                }
                if target != page {
                    page_annotations(update, target)?.push(annotation);
                    continue;
                }
            }
            kept.push(annotation);
        }
        *page_annotations(update, page)? = kept;
    }
    for (id, note) in &model.notes {
        if !model.file_notes.contains_key(id) {
            let page = object_id(&note.page)
                .ok_or_else(|| lopdf::Error::Syntax("a note has no page".into()))?;
            let added = update.new_document.add_object(note_dictionary(note, page));
            page_annotations(update, page)?.push(Object::Reference(added));
        }
    }
    Ok(())
}

fn save_fields(model: &Model, update: &mut IncrementalDocument) -> Result<(), lopdf::Error> {
    let changed: Vec<(&String, Option<&String>)> = model
        .fields
        .iter()
        .filter(|(name, value)| model.file_fields.get(*name) != Some(value))
        .map(|(name, value)| (name, Some(value)))
        .chain(
            model
                .file_fields
                .keys()
                .filter(|name| !model.fields.contains_key(*name))
                .map(|name| (name, None)),
        )
        .collect();
    if changed.is_empty() {
        return Ok(());
    }
    let previous = update.get_prev_documents();
    let form = previous
        .catalog()
        .and_then(|catalog| catalog.get(b"AcroForm"))?;
    let form_id = form.as_reference().ok();
    for (name, value) in changed {
        let &found = model
            .field_ids
            .get(name)
            .ok_or_else(|| lopdf::Error::DictKey(name.clone()))?;
        let dictionary = edited(update, found)?;
        match value {
            Some(value) => dictionary.set("V", text_string(value)),
            None => {
                dictionary.remove(b"V");
            }
        }
    }
    if let Some(form_id) = form_id {
        edited(update, form_id)?.set("NeedAppearances", true);
    }
    Ok(())
}

pub(crate) fn current(model: &Model) -> Result<Cow<'_, [u8]>, Unwritable> {
    if model.notes == model.file_notes && model.fields == model.file_fields {
        return Ok(Cow::Borrowed(model.file.as_slice()));
    }
    incremental(&model.file, |update| {
        save_notes(model, update)?;
        save_fields(model, update)
    })
    .map(Cow::Owned)
    .map_err(failed)
}

pub(crate) fn rotate(file: &[u8], page: ObjectId, degrees: i64) -> Result<Vec<u8>, lopdf::Error> {
    incremental(file, |update| {
        edited(update, page)?.set("Rotate", degrees);
        Ok(())
    })
}

pub(crate) fn reorder(file: &[u8], order: &[ObjectId]) -> Result<Vec<u8>, lopdf::Error> {
    incremental(file, |update| {
        let root = update
            .get_prev_documents()
            .catalog()?
            .get(b"Pages")?
            .as_reference()?;
        for &id in order {
            let previous = update.get_prev_documents();
            let page = previous.get_dictionary(id)?;
            if page.get(b"Parent").and_then(Object::as_reference).ok() == Some(root) {
                continue;
            }
            // Flattening the page tree loses attributes provided by intermediate parents.
            let mut moved = page.clone();
            for key in ["Resources", "MediaBox", "CropBox", "Rotate"] {
                if !page.has(key.as_bytes())
                    && let Some(value) = inherited(previous, page, key.as_bytes())
                {
                    moved.set(key, value.clone());
                }
            }
            moved.set("Parent", root);
            update.new_document.set_object(id, moved);
        }
        let pages = edited(update, root)?;
        pages.set(
            "Kids",
            order
                .iter()
                .copied()
                .map(Object::Reference)
                .collect::<Vec<_>>(),
        );
        pages.set("Count", i64::try_from(order.len())?);
        Ok(())
    })
}

fn incremental(
    file: &[u8],
    change: impl FnOnce(&mut IncrementalDocument) -> Result<(), lopdf::Error>,
) -> Result<Vec<u8>, lopdf::Error> {
    let mut update = IncrementalDocument::create_from(file.to_vec(), Document::load_mem(file)?);
    change(&mut update)?;
    let mut bytes = Vec::with_capacity(file.len() + 1024);
    update.save_to(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn id_of(page: &Page) -> Option<ObjectId> {
    object_id(&page.id).filter(|id| page_id(*id) == page.id)
}
