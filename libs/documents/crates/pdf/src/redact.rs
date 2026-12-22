mod place;

use std::collections::HashSet;

use lopdf::{
    DEFAULT_MAX_DECOMPRESSED_SIZE, Dictionary, Document, Object, ObjectId, Stream,
    content::{Content, Operation},
};
use place::{
    Graphics, IDENTITY, State, box_of, hits, is_path_paint, landing, multiply, path_points_of,
};

use crate::read::{inherited, numbers};

const DEEPEST_FORM: usize = 16;

fn unsure(name: &[u8]) -> String {
    format!(
        "The page draws {}, which a redaction cannot look into, so it redacts nothing.",
        String::from_utf8_lossy(name)
    )
}

/// Takes the words out of a mark around something that a redaction removed, because they can repeat it.
fn forget_words(
    document: &Document,
    resources: &Dictionary,
    mark: &mut Operation,
) -> Result<(), String> {
    match mark.operands.as_mut_slice() {
        [Object::Name(_)] => Ok(()),
        [Object::Name(_), Object::Dictionary(properties)] => {
            properties
                .as_hashmap_mut()
                .retain(|_, value| !holds_words(value));
            Ok(())
        }
        [Object::Name(_), Object::Name(name)] => {
            let properties = resources
                .get_deref(b"Properties", document)
                .and_then(Object::as_dict)
                .and_then(|names| names.get_deref(name, document))
                .and_then(Object::as_dict)
                .map_err(|_| unsure(b"marked content with unreadable properties"))?;
            // Other content can share these properties.
            let words: [&[u8]; 3] = [b"ActualText", b"Alt", b"E"];
            if words.iter().any(|key| properties.has(key)) {
                return Err(unsure(b"marked content with shared alternate text"));
            }
            Ok(())
        }
        _ => Err(unsure(b"marked content with unreadable properties")),
    }
}

fn holds_words(value: &Object) -> bool {
    match value {
        Object::Null
        | Object::Boolean(_)
        | Object::Integer(_)
        | Object::Real(_)
        | Object::Name(_) => false,
        Object::Array(items) => items.iter().any(holds_words),
        Object::Dictionary(entries) => entries.iter().any(|(_, value)| holds_words(value)),
        Object::String(..) | Object::Stream(_) | Object::Reference(_) => true,
    }
}

fn failed(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn dictionary_of(document: &Document, object: &Object) -> Option<Dictionary> {
    let (_, object) = document.dereference(object).ok()?;
    object.as_dict().ok().cloned()
}

fn xobject(document: &Document, resources: &Dictionary, name: &[u8]) -> Option<ObjectId> {
    let (_, objects) = document.dereference(resources.get(b"XObject").ok()?).ok()?;
    objects.as_dict().ok()?.get(name).ok()?.as_reference().ok()
}

fn xobject_names(document: &Document, resources: &Dictionary) -> HashSet<Vec<u8>> {
    resources
        .get(b"XObject")
        .ok()
        .and_then(|object| dictionary_of(document, object))
        .map(|dict| dict.iter().map(|(name, _)| name.clone()).collect())
        .unwrap_or_default()
}

fn fresh_xobject_name(used: &mut HashSet<Vec<u8>>, counter: &mut usize) -> Vec<u8> {
    loop {
        let candidate = format!("FmR{}", *counter).into_bytes();
        *counter += 1;
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
}

fn with_forms(
    document: &Document,
    resources: &Dictionary,
    forms: &[(Vec<u8>, ObjectId)],
) -> Dictionary {
    let mut resources = resources.clone();
    let mut listed = resources
        .get(b"XObject")
        .ok()
        .and_then(|object| dictionary_of(document, object))
        .unwrap_or_default();
    for (name, id) in forms {
        listed.set(name.clone(), Object::Reference(*id));
    }
    resources.set("XObject", Object::Dictionary(listed));
    resources
}

fn names_drawn(content: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let operations = Content::decode(content).map_err(failed)?.operations;
    Ok(operations
        .into_iter()
        .filter(|operation| operation.operator == "Do")
        .filter_map(|operation| Some(operation.operands.first()?.as_name().ok()?.to_owned()))
        .collect())
}

/// Takes the pictures and forms that the redaction replaced out of every list in the file, unless
/// something else still draws them. Pages can share a list, and would keep what they never drew.
fn forget_undrawn(document: &mut Document, replaced: &HashSet<ObjectId>) -> Result<(), String> {
    if replaced.is_empty() {
        return Ok(());
    }
    let mut drawn = HashSet::new();
    let mut names = HashSet::new();
    let mut note = |content: &[u8], resources: Option<Dictionary>| -> Result<(), String> {
        for name in names_drawn(content)? {
            match resources
                .as_ref()
                .and_then(|listed| xobject(document, listed, &name))
            {
                Some(id) => _ = drawn.insert(id),
                // A form without a list of its own draws from the list of its page.
                None => _ = names.insert(name),
            }
        }
        Ok(())
    };
    for page in document.page_iter() {
        let content = document
            .get_page_content_with_limit(page, DEFAULT_MAX_DECOMPRESSED_SIZE)
            .map_err(failed)?;
        note(&content, Some(resources_of(document, page)))?;
    }
    for object in document.objects.values() {
        let Ok(dictionary) = object
            .as_dict()
            .or_else(|_| object.as_stream().map(|stream| &stream.dict))
        else {
            continue;
        };
        let resources = dictionary
            .get(b"Resources")
            .ok()
            .and_then(|resources| dictionary_of(document, resources));
        let is_form = dictionary
            .get(b"Subtype")
            .and_then(Object::as_name)
            .is_ok_and(|kind| kind == b"Form");
        let mut contents = Vec::new();
        if let Ok(stream) = object.as_stream()
            && (is_form || resources.is_some())
        {
            contents.push(stream);
        }
        // The letters of a font can be drawings too.
        if let Ok(letters) = dictionary.get_deref(b"CharProcs", document) {
            let letters = letters.as_dict().map_err(failed)?;
            contents.extend(letters.iter().filter_map(|(_, letter)| {
                let (_, letter) = document.dereference(letter).ok()?;
                letter.as_stream().ok()
            }));
        }
        for stream in contents {
            let content = stream
                .decompressed_content_with_limit(DEFAULT_MAX_DECOMPRESSED_SIZE)
                .map_err(failed)?;
            note(&content, resources.clone())?;
        }
    }
    let stays = |name: &Vec<u8>, listed: &mut Object| {
        !listed
            .as_reference()
            .is_ok_and(|id| replaced.contains(&id) && !drawn.contains(&id))
            || names.contains(name)
    };
    let mut shared = Vec::new();
    for object in document.objects.values_mut() {
        let dictionary = match object {
            Object::Dictionary(dictionary) => dictionary,
            Object::Stream(stream) => &mut stream.dict,
            _ => continue,
        };
        let resources = match dictionary.get_mut(b"Resources") {
            Ok(Object::Dictionary(resources)) => resources,
            _ => dictionary,
        };
        match resources.get_mut(b"XObject") {
            Ok(Object::Dictionary(listed)) => listed.as_hashmap_mut().retain(stays),
            Ok(Object::Reference(id)) => shared.push(*id),
            _ => {}
        }
    }
    for id in shared {
        if let Ok(listed) = document.get_dictionary_mut(id) {
            listed.as_hashmap_mut().retain(stays);
        }
    }
    document.prune_objects();
    Ok(())
}

/// Drops the copies of a drawing that other programs keep beside it.
fn forget_copies(dictionary: &mut Dictionary) {
    for name in [b"PieceInfo".as_slice(), b"Metadata", b"Thumb"] {
        dictionary.remove(name);
    }
}

fn resources_of(document: &Document, page: ObjectId) -> Dictionary {
    document
        .get_dictionary(page)
        .ok()
        .and_then(|dictionary| inherited(document, dictionary, b"Resources"))
        .and_then(|resources| dictionary_of(document, resources))
        .unwrap_or_default()
}

struct OperationsResult {
    kept: Vec<Operation>,
    modified: bool,
    forms: Vec<(Vec<u8>, ObjectId)>,
    unclosed_q: usize,
}

struct Redaction<'r> {
    document: &'r mut Document,
    rects: &'r [[f64; 4]],
    /// The pictures and forms that this page no longer draws as they were.
    replaced: HashSet<ObjectId>,
}

impl Redaction<'_> {
    fn operations(
        &mut self,
        operations: Vec<Operation>,
        resources: &Dictionary,
        mut state: State,
        depth: usize,
    ) -> Result<OperationsResult, String> {
        let mut kept = Vec::with_capacity(operations.len());
        let mut modified = false;
        let mut forms: Vec<(Vec<u8>, ObjectId)> = Vec::new();
        let mut used_xobjects = xobject_names(self.document, resources);
        let mut next_xobject = 0usize;
        let mut path_ops: Vec<Operation> = Vec::new();
        let mut path_points: Vec<(f64, f64)> = Vec::new();
        let mut path_has_clip = false;
        let mut open_marks: Vec<usize> = Vec::new();
        let mut point_marks: Vec<usize> = Vec::new();
        let mut marks_to_empty: HashSet<usize> = HashSet::new();
        let mut removed = false;

        for operation in operations {
            if std::mem::take(&mut removed) {
                modified = true;
                marks_to_empty.extend(&open_marks);
            }
            if path_points_of(&operation, state.now.matrix, &mut path_points) {
                path_ops.push(operation);
                continue;
            }
            if matches!(operation.operator.as_str(), "W" | "W*") {
                path_has_clip = true;
                path_ops.push(operation);
                continue;
            }
            if operation.operator == "n" {
                kept.append(&mut path_ops);
                kept.push(operation);
                path_points.clear();
                path_has_clip = false;
                continue;
            }
            if is_path_paint(&operation.operator) {
                let hit = !path_points.is_empty() && hits(box_of(&path_points), self.rects);
                if hit {
                    removed = true;
                    if path_has_clip {
                        kept.append(&mut path_ops);
                        kept.push(Operation::new("n", Vec::new()));
                    } else {
                        path_ops.clear();
                    }
                } else {
                    kept.append(&mut path_ops);
                    kept.push(operation);
                }
                path_points.clear();
                path_has_clip = false;
                continue;
            }
            if !path_ops.is_empty() {
                kept.append(&mut path_ops);
                path_points.clear();
                path_has_clip = false;
            }
            match operation.operator.as_str() {
                "BMC" | "BDC" => open_marks.push(kept.len()),
                "DP" => point_marks.push(kept.len()),
                "EMC" => {
                    open_marks.pop();
                }
                _ => {}
            }

            if operation.operator == "Do" {
                match self.object(&operation, resources, &state, depth)? {
                    ObjectOutcome::Keep => kept.push(operation),
                    ObjectOutcome::Remove => removed = true,
                    ObjectOutcome::ReplaceForm { new_id } => {
                        removed = true;
                        let fresh = fresh_xobject_name(&mut used_xobjects, &mut next_xobject);
                        kept.push(Operation::new("Do", vec![Object::Name(fresh.clone())]));
                        forms.push((fresh, new_id));
                    }
                }
            } else if state.step(&operation, self.rects) {
                removed = true;
            } else {
                kept.push(operation);
            }
        }
        if !path_ops.is_empty() {
            kept.append(&mut path_ops);
        }
        if removed {
            modified = true;
            marks_to_empty.extend(&open_marks);
        }
        if modified {
            // A point does not say what it describes.
            marks_to_empty.extend(&point_marks);
        }
        for mark in marks_to_empty {
            forget_words(self.document, resources, &mut kept[mark])?;
        }
        Ok(OperationsResult {
            kept,
            modified,
            forms,
            unclosed_q: state.stack.len(),
        })
    }

    fn object(
        &mut self,
        operation: &Operation,
        resources: &Dictionary,
        state: &State,
        depth: usize,
    ) -> Result<ObjectOutcome, String> {
        let name = operation
            .operands
            .first()
            .and_then(|name| name.as_name().ok())
            .unwrap_or_default();
        let id = xobject(self.document, resources, name).ok_or_else(|| unsure(name))?;
        let kind = self
            .document
            .get_object(id)
            .and_then(Object::as_stream)
            .and_then(|stream| stream.dict.get(b"Subtype"))
            .and_then(Object::as_name)
            .map_err(|_| unsure(name))?;
        let outcome = match kind {
            b"Image" if hits(state.image_box(), self.rects) => ObjectOutcome::Remove,
            b"Image" => ObjectOutcome::Keep,
            b"Form" if depth < DEEPEST_FORM => self
                .form(id, resources, state, depth + 1)?
                .map_or(ObjectOutcome::Keep, |new_id| ObjectOutcome::ReplaceForm {
                    new_id,
                }),
            _ => return Err(unsure(name)),
        };
        if !matches!(outcome, ObjectOutcome::Keep) {
            self.replaced.insert(id);
        }
        Ok(outcome)
    }

    fn form(
        &mut self,
        id: ObjectId,
        outer: &Dictionary,
        state: &State,
        depth: usize,
    ) -> Result<Option<ObjectId>, String> {
        let stream = self
            .document
            .get_object(id)
            .and_then(Object::as_stream)
            .map_err(failed)?
            .clone();
        let matrix = stream
            .dict
            .get(b"Matrix")
            .ok()
            .and_then(|matrix| numbers(self.document, matrix))
            .and_then(|numbers| <[f64; 6]>::try_from(numbers).ok())
            .unwrap_or(IDENTITY);
        let graphics = multiply(matrix, state.now.matrix);
        let bounds = stream
            .dict
            .get(b"BBox")
            .ok()
            .and_then(|bounds| numbers(self.document, bounds))
            .and_then(|numbers| <[f64; 4]>::try_from(numbers).ok());
        if bounds.is_some_and(|bounds| !hits(landing(bounds, graphics), self.rects)) {
            return Ok(None);
        }
        let resources = match stream.dict.get(b"Resources") {
            Ok(resources) => dictionary_of(self.document, resources)
                .ok_or_else(|| "A form has broken resources.".to_owned())?,
            Err(_) => outer.clone(),
        };
        let content = stream
            .decompressed_content_with_limit(DEFAULT_MAX_DECOMPRESSED_SIZE)
            .map_err(failed)?;
        let operations = Content::decode(&content).map_err(failed)?.operations;
        let start = State::new(Graphics {
            matrix: graphics,
            ..state.now
        });
        let result = self.operations(operations, &resources, start, depth)?;
        if !result.modified {
            return Ok(None);
        }
        let content = Content {
            operations: result.kept,
        }
        .encode()
        .map_err(failed)?;
        let mut cloned = stream;
        forget_copies(&mut cloned.dict);
        let resources = with_forms(self.document, &resources, &result.forms);
        cloned.dict.set("Resources", resources);
        cloned.set_plain_content(content);
        Ok(Some(self.document.add_object(cloned)))
    }
}

enum ObjectOutcome {
    Keep,
    Remove,
    ReplaceForm { new_id: ObjectId },
}

fn black_boxes(operations: &mut Vec<Operation>, rects: &[[f64; 4]]) {
    operations.push(Operation::new("q", Vec::new()));
    operations.push(Operation::new("rg", vec![0.into(), 0.into(), 0.into()]));
    for &[left, bottom, right, top] in rects {
        let bounds = [left, bottom, right - left, top - bottom];
        operations.push(Operation::new("re", bounds.map(Object::Real).into()));
        operations.push(Operation::new("f", Vec::new()));
    }
    operations.push(Operation::new("Q", Vec::new()));
}

pub(crate) fn redact(file: &[u8], page: ObjectId, rects: &[[f64; 4]]) -> Result<Vec<u8>, String> {
    if rects.is_empty()
        || rects.iter().any(|&[left, bottom, right, top]| {
            let width = right - left;
            let height = top - bottom;
            !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0.
        })
    {
        return Err(
            "A redaction needs a finite rectangle with positive width and height.".to_owned(),
        );
    }
    let mut document = Document::load_mem(file).map_err(failed)?;
    let resources = resources_of(&document, page);
    let content = document
        .get_page_content_with_limit(page, DEFAULT_MAX_DECOMPRESSED_SIZE)
        .map_err(failed)?;
    let operations = Content::decode(&content).map_err(failed)?.operations;
    let mut redaction = Redaction {
        document: &mut document,
        rects,
        replaced: HashSet::new(),
    };
    let start = State::new(Graphics {
        matrix: IDENTITY,
        font_size: 12.0,
        leading: 0.0,
        char_space: 0.0,
        word_space: 0.0,
        h_scale: 1.0,
        rise: 0.0,
    });
    let result = redaction.operations(operations, &resources, start, 0)?;
    let replaced = redaction.replaced;
    let mut wrapped =
        Vec::with_capacity(result.kept.len() + result.unclosed_q + 2 + rects.len() * 2 + 3);
    wrapped.push(Operation::new("q", Vec::new()));
    wrapped.extend(result.kept);
    for _ in 0..=result.unclosed_q {
        wrapped.push(Operation::new("Q", Vec::new()));
    }
    black_boxes(&mut wrapped, rects);
    let content = Content {
        operations: wrapped,
    }
    .encode()
    .map_err(failed)?;
    let content = document.add_object(Stream::new(Dictionary::new(), content));
    let resources = with_forms(&document, &resources, &result.forms);
    let dictionary = document.get_dictionary_mut(page).map_err(failed)?;
    forget_copies(dictionary);
    dictionary.set("Resources", resources);
    dictionary.set("Contents", content);
    let removed_annots = remove_notes(&mut document, page, rects).map_err(failed)?;
    strip_redacted_metadata(&mut document, &removed_annots);
    document.prune_objects();
    forget_undrawn(&mut document, &replaced)?;
    let mut bytes = Vec::with_capacity(file.len());
    document.save_to(&mut bytes).map_err(failed)?;
    Ok(bytes)
}

fn remove_notes(
    document: &mut Document,
    page: ObjectId,
    rects: &[[f64; 4]],
) -> Result<HashSet<ObjectId>, lopdf::Error> {
    let Ok(annotations) = document.get_dictionary(page)?.get(b"Annots") else {
        return Ok(HashSet::new());
    };
    let (_, annotations) = document.dereference(annotations)?;
    let mut removed = HashSet::new();
    let mut kept = Vec::new();
    for annotation in annotations.as_array()? {
        let bounds = document
            .dereference(annotation)
            .ok()
            .and_then(|(_, annotation)| annotation.as_dict().ok())
            .and_then(|annotation| annotation.get(b"Rect").ok())
            .and_then(|rect| numbers(document, rect))
            .and_then(|rect| <[f64; 4]>::try_from(rect).ok());
        if bounds.is_some_and(|bounds| hits(bounds, rects)) {
            if let Ok(id) = annotation.as_reference() {
                removed.insert(id);
            }
        } else {
            kept.push(annotation.clone());
        }
    }
    document
        .get_dictionary_mut(page)?
        .set("Annots", Object::Array(kept));
    Ok(removed)
}

fn strip_redacted_metadata(document: &mut Document, removed_annots: &HashSet<ObjectId>) {
    let Ok(catalog_id) = document.trailer.get(b"Root").and_then(Object::as_reference) else {
        return;
    };
    // Tagged-PDF structure trees can carry verbatim `/ActualText` or `/Alt` copies of redacted text.
    if let Ok(catalog) = document.get_dictionary_mut(catalog_id) {
        catalog.remove(b"StructTreeRoot");
    }
    if removed_annots.is_empty() {
        return;
    }
    let acro_entry = document
        .get_dictionary(catalog_id)
        .ok()
        .and_then(|catalog| catalog.get(b"AcroForm").ok().cloned());
    let acro_id = acro_entry
        .as_ref()
        .and_then(|form| form.as_reference().ok());
    let fields_entry = acro_entry
        .as_ref()
        .and_then(|form| dictionary_of(document, form))
        .and_then(|form| form.get(b"Fields").ok().cloned());
    let fields_id = fields_entry
        .as_ref()
        .and_then(|fields| fields.as_reference().ok());
    let mut field_ids = Vec::new();
    if let Some(fields) = fields_entry.as_ref()
        && let Ok((_, Object::Array(entries))) = document.dereference(fields)
    {
        for entry in entries {
            if let Ok(id) = entry.as_reference() {
                field_ids.push(id);
            }
        }
    }
    let mut stack = field_ids;
    let mut visited = HashSet::new();
    while let Some(id) = stack.pop() {
        if !visited.insert(id) {
            continue;
        }
        let kids: Vec<ObjectId> = document
            .get_dictionary(id)
            .ok()
            .and_then(|dict| dict.get(b"Kids").ok())
            .and_then(|kids| document.dereference(kids).ok())
            .and_then(|(_, obj)| obj.as_array().ok())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_reference().ok())
                    .collect()
            })
            .unwrap_or_default();
        let has_removed_kid = kids.iter().any(|kid| removed_annots.contains(kid));
        if removed_annots.contains(&id) || has_removed_kid {
            if let Ok(dict) = document.get_dictionary_mut(id) {
                dict.remove(b"V");
                dict.remove(b"DV");
                dict.remove(b"RV");
                dict.remove(b"AP");
                if has_removed_kid {
                    let kept_kids: Vec<Object> = kids
                        .iter()
                        .filter(|kid| !removed_annots.contains(kid))
                        .map(|kid| Object::Reference(*kid))
                        .collect();
                    dict.set("Kids", Object::Array(kept_kids));
                }
            }
        }
        stack.extend(kids);
    }
    let filter_fields = |entries: Vec<Object>| -> Vec<Object> {
        entries
            .into_iter()
            .filter(|entry| {
                entry
                    .as_reference()
                    .ok()
                    .is_none_or(|id| !removed_annots.contains(&id))
            })
            .collect()
    };
    if let Some(fields_id) = fields_id {
        if let Ok(Object::Array(entries)) = document.get_object_mut(fields_id) {
            *entries = filter_fields(std::mem::take(entries));
        }
    } else if let Some(acro_id) = acro_id {
        if let Ok(form) = document.get_dictionary_mut(acro_id)
            && let Ok(Object::Array(entries)) = form.get(b"Fields").cloned()
        {
            form.set("Fields", Object::Array(filter_fields(entries)));
        }
    } else if let Ok(catalog) = document.get_dictionary_mut(catalog_id)
        && let Ok(Object::Dictionary(form)) = catalog.get_mut(b"AcroForm")
        && let Ok(Object::Array(entries)) = form.get(b"Fields").cloned()
    {
        form.set("Fields", Object::Array(filter_fields(entries)));
    }
}
