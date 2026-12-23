use document::{Assets, Format as _, RefusedReason, hash_from_hex};
use lopdf::{
    Dictionary, Document, Object, ObjectId, Stream, decode_text_string, dictionary, text_string,
};
use serde_json::{Value, json};

use self::testing::Open;
use crate::{Change, Model, Pdf};

#[path = "../../document/testing.rs"]
mod testing;

fn text(words: &str, x: i64, y: i64) -> String {
    format!("BT /F1 12 Tf {x} {y} Td ({words}) Tj ET ")
}

fn whole_page() -> Vec<Object> {
    [0, 0, 612, 792].map(Object::Integer).to_vec()
}

/// A file whose pages draw this. A page has the fonts F1 and F2 and each form, picture and property that it names.
/// The first page also has the field "name", and the structure of the document repeats the secret.
fn pdf_of(pages: &[&str]) -> Document {
    let mut document = Document::with_version("1.7");
    let root = document.new_object_id();
    let font = document.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let wide = document.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "Song", "Encoding" => "UniGB-UTF16-H",
    });
    let fonts = dictionary! { "F1" => font, "F2" => wide };
    let form = |first: &str, second: &str| {
        let held = dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => whole_page(),
            "Resources" => dictionary! { "Font" => fonts.clone() },
        };
        Stream::new(
            held,
            (text(first, 260, 600) + &text(second, 260, 500)).into_bytes(),
        )
    };
    let scan = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => 6, "Height" => 1,
        "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
    };
    let named: [(&str, &str, Object); 5] = [
        (
            "XObject",
            "Form",
            form("secret number", "kept in the form").into(),
        ),
        (
            "XObject",
            "Stamps",
            form("first stamp", "second stamp").into(),
        ),
        (
            "XObject",
            "Scan",
            Stream::new(scan, b"secret".to_vec()).into(),
        ),
        ("Properties", "Number", dictionary! { "MCID" => 1 }.into()),
        (
            "Properties",
            "Words",
            dictionary! { "Alt" => Object::string_literal("secret") }.into(),
        ),
    ];
    let named = named.map(|(kind, name, object)| (kind, name, document.add_object(object)));
    let mut kids = Vec::new();
    for page in pages {
        let mut resources = dictionary! { "Font" => fonts.clone() };
        for kind in ["XObject", "Properties"] {
            let used = |known: &&(&str, &str, _)| {
                known.0 == kind && page.contains(&format!("/{} ", known.1))
            };
            let held = named
                .iter()
                .filter(used)
                .map(|(_, name, id)| (*name, Object::Reference(*id)));
            resources.set(kind, held.collect::<Dictionary>());
        }
        let content = Stream::new(Dictionary::new(), page.as_bytes().to_vec());
        let content = document.add_object(content);
        let page = dictionary! {
            "Type" => "Page", "Parent" => root, "Contents" => content, "Resources" => resources,
        };
        kids.push(Object::Reference(document.add_object(page)));
    }
    let field = document.add_object(dictionary! {
        "T" => Object::string_literal("name"), "FT" => "Tx", "Subtype" => "Widget",
        "V" => Object::string_literal("Ana"), "DV" => Object::string_literal("original name"),
        "Rect" => vec![72.into(), 530.into(), 246.into(), 555.into()],
    });
    let first = kids[0].as_reference().unwrap();
    let first = document.get_dictionary_mut(first).unwrap();
    first.set("Annots", vec![Object::Reference(field)]);
    let form = document.add_object(dictionary! { "Fields" => vec![Object::Reference(field)] });
    let structure = document.add_object(dictionary! {
        "Type" => "StructTreeRoot", "ActualText" => Object::string_literal("secret number"),
    });
    let count = i64::try_from(kids.len()).unwrap();
    document.objects.insert(
        root,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => kids, "Count" => count, "MediaBox" => whole_page(),
        }),
    );
    let catalog = document.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => root, "AcroForm" => form, "StructTreeRoot" => structure,
    });
    document.trailer.set("Root", catalog);
    document.prune_objects();
    document
}

fn bytes(mut document: Document) -> Vec<u8> {
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    bytes
}

fn pdf(first: &str) -> Vec<u8> {
    bytes(pdf_of(&[
        &text(first, 72, 700),
        &text("second page", 72, 700),
    ]))
}

fn read(file: &[u8]) -> Model {
    Pdf::read(file, &mut Assets::default()).unwrap()
}

fn text_of(file: &[u8], page: u32) -> String {
    let document = Document::load_mem(file).unwrap();
    document.extract_text(&[page]).unwrap_or_default()
}

fn count(file: &[u8], words: &str) -> usize {
    let found = file.windows(words.len());
    found.filter(|found| *found == words.as_bytes()).count()
}

fn ops(ops: Value) -> Value {
    json!({ "kind": "ops", "ops": ops })
}

fn work(work: Value) -> Value {
    json!({ "kind": "work", "work": work })
}

fn field(value: Value) -> Value {
    json!({ "op": "setField", "name": "name", "value": value })
}

fn note(page: u32, text: &str, y: f64) -> Value {
    json!({ "op": "addNote", "page": page, "text": text, "x": 72.123_456_789, "y": y })
}

fn notes(model: &Model) -> Vec<&str> {
    let mut notes: Vec<_> = model.notes.values().map(|note| &*note.text).collect();
    notes.sort_unstable();
    notes
}

#[test]
fn notes_and_values_go_after_each_old_byte() {
    let file = pdf("visible words");
    let mut open = Open::<Pdf>::new(&file);
    let unedited = Pdf::write(open.model(), &file, &[], &Assets::default()).unwrap();
    assert_eq!(unedited, file);
    open.edit(ops(json!([
        note(1, "Look here", 700.987_654_321),
        field(json!("Βίκυ"))
    ])));
    let new = open.save(&file);
    assert!(new.starts_with(&file));
    let again = read(&new);
    assert!(again.notes.values().eq(open.model().notes.values()));
    assert_eq!(again.fields["name"], "Βίκυ");
    // A field that was emptied can be filled again.
    let mut open = Open::<Pdf>::new(&new);
    open.edit(ops(json!([field(json!(null))])));
    let empty = open.save(&new);
    assert!(read(&empty).fields.is_empty());
    let mut open = Open::<Pdf>::new(&empty);
    open.edit(ops(json!([field(json!("Ada"))])));
    assert_eq!(read(&open.save(&empty)).fields["name"], "Ada");
}

#[test]
fn a_note_inside_the_page_itself_can_change_and_go_beside_a_field() {
    let mut document = pdf_of(&[&text("visible words", 72, 700)]);
    let page = document.get_pages()[&1];
    let page = document.get_dictionary_mut(page).unwrap();
    let annotations = page.get_mut(b"Annots").unwrap().as_array_mut().unwrap();
    for label in ["first", "second"] {
        annotations.push(Object::Dictionary(dictionary! {
            "Subtype" => "Text", "Contents" => Object::string_literal(label),
            "Rect" => vec![1.into(), 2.into(), 4.into(), 8.into()],
        }));
    }
    let file = bytes(document);
    let mut open = Open::<Pdf>::new(&file);
    let mut found = open.model().notes.clone().into_iter();
    let (first, _) = found.next().unwrap();
    let (second, mut note) = found.next().unwrap();
    note.text = "updated".to_owned();
    open.edit(json!({ "kind": "note", "id": first, "note": null }));
    open.edit(json!({ "kind": "note", "id": second, "note": note }));
    let again = read(&open.save(&file));
    assert_eq!(notes(&again), ["updated"]);
    assert_eq!(again.fields["name"], "Ana");
}

#[test]
fn pages_keep_their_settings_through_a_batch_that_goes_on_from_its_own_pages() {
    let mut document = pdf_of(&[&text("one", 72, 700), &text("two", 72, 700)]);
    let catalog = document.catalog().unwrap();
    let inner = catalog.get(b"Pages").unwrap().as_reference().unwrap();
    let root = document.add_object(dictionary! {
        "Type" => "Pages", "Count" => 2, "Kids" => vec![Object::Reference(inner)],
    });
    document.catalog_mut().unwrap().set("Pages", root);
    let pages = document.get_dictionary_mut(inner).unwrap();
    pages.set("Parent", root);
    pages.set("Rotate", 90);
    pages.set(
        "CropBox",
        vec![10.into(), 10.into(), 570.into(), 760.into()],
    );
    let file = bytes(document);
    let mut open = Open::<Pdf>::new(&file);
    let mut expected = open.model().pages.clone();
    expected[1].rotation = 180;
    let swap = json!({ "op": "movePage", "page": 1, "to": 2 });
    open.edit(ops(
        json!([swap, { "op": "rotatePage", "page": 1, "degrees": 90 }, swap]),
    ));
    let new = open.save(&file);
    assert_eq!(read(&new).pages, expected);
    assert!(text_of(&new, 1).contains("one"));
    let document = Document::load_mem(&new).unwrap();
    let first = document.get_dictionary(document.get_pages()[&1]).unwrap();
    assert!(crate::read::inherited(&document, first, b"CropBox").is_some());
}

#[test]
fn a_change_that_the_file_cannot_hold_or_only_the_host_makes_is_refused_as_a_whole() {
    let mut open = Open::<Pdf>::new(&pdf("visible words"));
    let model = open.model();
    let (first, asset, pages) = (
        model.pages[0].id.clone(),
        model.asset.clone(),
        model.pages.clone(),
    );
    let order = |pages: Value| work(json!({ "kind": "order", "pages": pages }));
    let moved = |to: u32| json!({ "op": "movePage", "page": 1, "to": to });
    let redact = |page: u32, rects: Value| json!({ "op": "redact", "page": page, "rects": rects });
    for change in [
        order(json!([])),
        order(json!([first])),
        order(json!([first, first])),
        ops(json!([moved(0)])),
        ops(json!([moved(3)])),
        ops(json!([redact(0, json!([AREA]))])),
        ops(json!([redact(1, json!([]))])),
        ops(json!([redact(1, json!([[60, 590, 60, 625]]))])),
        ops(json!([redact(1, json!([[300, 590, 60, 625]]))])),
        ops(json!([{ "op": "setField", "name": "missing", "value": "x" }])),
        ops(json!([field(json!("x")), moved(3)])),
        json!({ "kind": "group", "changes": [{ "kind": "base", "asset": asset, "pages": pages, "attached": false }] }),
    ] {
        assert_eq!(open.refused(0, change), RefusedReason::Invalid);
    }
}

#[test]
fn a_late_change_never_lands_on_another_page() {
    let mut open = Open::<Pdf>::new(&pdf("visible words"));
    let [first, second] = &open.model().pages[..] else {
        panic!("two pages");
    };
    let (first, second) = (first.id.clone(), second.id.clone());
    open.edit(work(json!({ "kind": "order", "pages": [second, first] })));
    for op in [
        json!({ "op": "redact", "page": 1, "rects": [AREA] }),
        json!({ "op": "removePage", "page": 1 }),
        json!({ "op": "movePage", "page": 1, "to": 2 }),
        json!({ "op": "rotatePage", "page": 1, "degrees": 90 }),
        note(1, "hi", 10.),
    ] {
        assert_eq!(open.refused(0, ops(json!([op]))), RefusedReason::Behind);
    }
    // The editor names the pages. It has to read them again rather than to send the change again.
    let late = work(json!({ "kind": "order", "pages": [first, second] }));
    assert_eq!(open.refused(0, late), RefusedReason::Invalid);
    let mut open = Open::<Pdf>::new(&pdf("visible words"));
    assert!(open.outside(&pdf("updated words")));
    let late = work(json!({ "kind": "redact", "page": first, "rects": [AREA] }));
    assert_eq!(open.refused(0, late), RefusedReason::Invalid);
}

#[test]
fn an_outside_write_and_a_value_from_here_both_stay_unless_they_meet() {
    let file = pdf("visible words");
    let mut open = Open::<Pdf>::new(&file);
    open.edit(ops(json!([field(json!("Lee"))])));
    let page = pdf("updated words");
    let mut other = Open::<Pdf>::new(&page);
    other.edit(ops(json!([field(json!("Pat"))])));
    let page_and_field = other.save(&page);
    assert!(!open.outside(&page_and_field));
    assert_eq!(open.model().fields["name"], "Lee");
    assert!(open.outside(&page));
    let new = open.save(&page);
    assert_eq!(text_of(&new, 1), text_of(&page, 1));
    assert_eq!(read(&new).fields["name"], "Lee");
    // With the value in the file, the other program knows it.
    open.rotate(&new);
    assert!(open.outside(&page_and_field));
    assert_eq!(open.model().fields["name"], "Pat");
    let unedited = Pdf::write(open.model(), &page_and_field, &[], &Assets::default()).unwrap();
    assert_eq!(unedited, page_and_field);
    let third = pdf("third version");
    assert!(open.outside(&third));
    assert_eq!(text_of(&open.save(&third), 1), text_of(&third, 1));
}

/// Where the secret stands.
const AREA: [f64; 4] = [250., 590., 420., 620.];

/// A redaction of the area, and of a place beside it.
fn redaction() -> Value {
    ops(json!([{ "op": "redact", "page": 1, "rects": [[430., 590., 500., 620.], AREA] }]))
}

#[test]
fn a_redaction_leaves_the_words_nowhere_and_the_rest_in_place() {
    let secret = text("secret number", 260, 600);
    let public = format!(
        "/Span << /ActualText (kept words) >> BDC {} EMC 73 701 m 120 710 l S",
        text("public", 72, 100)
    );
    for drawn in [
        secret.clone(),
        "q 1 0 0 1 0 0 cm /Form Do Q".to_owned(),
        "q 100 0 0 20 260 595 cm /Scan Do Q".to_owned(),
        "q 100 0 0 20 260 595 cm BI /W 6 /H 1 /CS /G /BPC 8 ID secret EI Q".to_owned(),
        // Where the words land depends on what stands before them.
        "BT /F1 12 Tf 72 600 Td [(Prefix) -18000 (secret)] TJ ET".to_owned(),
        "BT /F1 12 Tf 72 600 Td (A prefix that reaches far to the right ) Tj (secret) Tj ET"
            .to_owned(),
        "BT /F1 12 Tf 260 500 Td 100 Ts (secret number) Tj ET".to_owned(),
        "BT /F1 12 Tf 260 700 Td -100 Ts (secret number) Tj ET".to_owned(),
        // The marks around them can repeat them.
        format!("/Span /Number BDC {secret} EMC"),
        format!("/Span << /ActualText (secret number) /MCID 1 >> BDC {secret} EMC"),
        format!("/P << /E (secret) >> BDC /Span << /Alt (secret) >> BDC {secret} EMC EMC"),
        format!("/P BMC /Span << /K [<< /T (secret) >>] >> BDC {secret} EMC EMC"),
        format!("/Span << /Alt (secret number) >> DP {secret}"),
    ] {
        let page = format!("{public} {drawn} 261 601 m 320 610 l S {public}");
        let file = bytes(pdf_of(&[&page, &text("second page", 260, 600)]));
        let mut open = Open::<Pdf>::new(&file);
        open.edit(redaction());
        assert!(open.needs_seal());
        let new = open.save(&file);
        assert_eq!(count(&new, "secret"), 0, "{drawn}");
        assert_eq!(count(&new, "261 601 m"), 0, "{drawn}");
        assert_eq!(count(&new, "73 701 m"), 2, "{drawn}");
        assert_eq!(count(&new, "kept words"), 2, "{drawn}");
        assert_eq!(
            count(&new, "kept in the form"),
            count(&file, "kept in the form")
        );
        assert_eq!(text_of(&new, 1).matches("public").count(), 2, "{drawn}");
        assert!(text_of(&new, 2).contains("second page"));
    }
    for unsure in [
        "/Unknown Do".to_owned(),
        // Other content can share these properties.
        format!("/Span /Words BDC {secret} EMC"),
        format!("/Span /Missing BDC {secret} EMC"),
    ] {
        let mut open = Open::<Pdf>::new(&bytes(pdf_of(&[&unsure])));
        assert_eq!(open.refused(0, redaction()), RefusedReason::Invalid);
    }
}

#[test]
fn what_a_redaction_takes_leaves_the_lists_that_pages_share() {
    let scan = "q 100 0 0 20 260 595 cm /Scan Do Q";
    let nothing = text("second page", 260, 600);
    for (first, second, left) in [
        ("/Form Do ", nothing.as_str(), 0),
        (scan, nothing.as_str(), 0),
        // Another page still shows it.
        ("/Form Do ", "/Form Do ", 1),
        (scan, scan, 1),
    ] {
        for apart in [false, true] {
            let mut document = pdf_of(&[first, second]);
            let pages = document.get_pages();
            let copy = document.add_object(Stream::new(Dictionary::new(), b"secret".to_vec()));
            let page = document.get_dictionary_mut(pages[&1]).unwrap();
            page.set("Thumb", copy);
            page.set("PieceInfo", dictionary! { "Drawing" => copy });
            let mut resources = page.remove(b"Resources").unwrap();
            let root = page.get(b"Parent").and_then(Object::as_reference).unwrap();
            if apart {
                let listed = resources.as_dict_mut().unwrap().remove(b"XObject").unwrap();
                let listed = document.add_object(listed);
                resources.as_dict_mut().unwrap().set("XObject", listed);
            }
            let page = document.get_dictionary_mut(pages[&2]).unwrap();
            page.remove(b"Resources");
            let root = document.get_dictionary_mut(root).unwrap();
            root.set("Resources", resources);
            let file = bytes(document);
            let mut open = Open::<Pdf>::new(&file);
            open.edit(redaction());
            let new = open.save(&file);
            assert_eq!(count(&new, "secret"), left, "{first} {second} {apart}");
            assert!(left == 1 || text_of(&new, 2).contains("second page"));
        }
    }
}

#[test]
fn a_redaction_changes_only_the_drawing_of_a_form_that_it_meets() {
    let twice = "q /Stamps Do Q q 1 0 0 1 0 100 cm /Stamps Do Q";
    let file = bytes(pdf_of(&[twice, "/Stamps Do"]));
    let mut open = Open::<Pdf>::new(&file);
    open.edit(redaction());
    let new = open.save(&file);
    // Each drawing on the first page lost another stamp, and the second page has both.
    assert_eq!(count(&new, "first stamp"), 2);
    assert_eq!(count(&new, "second stamp"), 2);
    let document = Document::load_mem(&new).unwrap();
    let page = document.get_dictionary(document.get_pages()[&2]).unwrap();
    let resources = page.get(b"Resources").unwrap().as_dict().unwrap();
    let forms = resources.get(b"XObject").unwrap().as_dict().unwrap();
    let form = document.get_object(forms.get(b"Stamps").unwrap().as_reference().unwrap());
    let form = &form.unwrap().as_stream().unwrap().content;
    assert_eq!(
        (count(form, "first stamp"), count(form, "second stamp")),
        (1, 1)
    );
}

#[test]
fn a_redaction_takes_notes_values_and_earlier_files_with_it() {
    let file = pdf("visible words");
    let mut open = Open::<Pdf>::new(&file);
    open.edit(ops(json!([note(1, "old note", 600.)])));
    let file = open.save(&file);
    let mut open = Open::<Pdf>::new(&file);
    open.edit(ops(json!([
        note(1, "new note", 600.),
        note(1, "above", 720.),
        note(2, "other page", 600.),
        field(json!("unsaved value")),
    ])));
    let redaction = json!({ "op": "redact", "page": 1, "rects": [[60., 525., 300., 620.]] });
    open.edit(ops(json!([redaction])));
    let new = open.save(&file);
    for model in [open.model(), &read(&new)] {
        assert_eq!(notes(model), ["above", "other page"]);
        assert!(model.fields.is_empty());
    }
    for words in [
        "old note",
        "new note",
        "Ana",
        "original name",
        "unsaved value",
    ] {
        assert_eq!(count(&new, words), 0, "{words}");
    }
    assert!(text_of(&new, 1).contains("visible words"));

    // A reader can ask for the file of an earlier revision by its hash.
    let mut assets = Assets::default();
    let mut model = Pdf::read(&file, &mut assets).unwrap();
    let before = hash_from_hex(&model.asset).unwrap();
    let change = Change::Ops {
        ops: serde_json::from_value(json!([redaction])).unwrap(),
    };
    Pdf::apply(&mut model, change, &[], &mut assets).unwrap();
    assert!(assets.get(&before).is_none());
    assert!(assets.get(&hash_from_hex(&model.asset).unwrap()).is_some());
}

fn in_catalog(document: &mut Document, name: &str, entry: impl Into<Object>) {
    document.catalog_mut().unwrap().set(name, entry);
}

fn on_page(document: &mut Document, number: u32) -> &mut Dictionary {
    let page = document.get_pages()[&number];
    document.get_dictionary_mut(page).unwrap()
}

fn whole(page: ObjectId) -> Vec<Object> {
    vec![page.into(), "Fit".into()]
}

#[test]
fn a_table_of_contents_says_only_what_the_pages_still_show() {
    let first = [
        text("Dismissal of Ana Lopez", 260, 600),
        text("4711", 260, 600),
        // The code of a ligature, and a word that a program cut.
        text(r"The of\256ce", 72, 700),
        text("Rent for M", 72, 680) + &text("ay", 142, 680),
        "BT /F2 12 Tf 260 600 Td <5F204F1F> Tj ET ".to_owned(),
        "BT /F2 12 Tf 72 660 Td <7B2C4E007AE0> Tj ET ".to_owned(),
    ];
    let second = text("Lopez saw the dismissal of Ana. Letter", 72, 700);
    let mut document = pdf_of(&[&first.concat(), &second]);
    let pages = document.get_pages();
    let entries = [
        // The other page still shows each of its words, but the heading is gone.
        ("Dismissal of Ana Lopez", 1, "█"),
        ("The office", 1, "The office"),
        ("RENT FOR MAY", 1, "RENT FOR MAY"),
        ("第一章", 1, "第一章"),
        ("Letter 4711 of Lopez", 2, "Letter █ of Lopez"),
        ("张伟, 第一章", 2, "█, 第一章"),
        ("Ana", 2, "Ana"),
    ];
    let ids = entries.map(|_| document.new_object_id());
    for (at, (title, page, _)) in entries.into_iter().enumerate() {
        let place = whole(pages[&page]);
        let mut entry = dictionary! { "Title" => text_string(title) };
        // An entry leads there by itself, by an action or by a name, and the last one leads back to the first.
        match at % 3 {
            0 => entry.set("Dest", place),
            1 => entry.set("A", dictionary! { "S" => "GoTo", "D" => place }),
            _ => entry.set("Dest", Object::string_literal(format!("place {page}"))),
        }
        entry.set("Next", ids[(at + 1) % ids.len()]);
        document.objects.insert(ids[at], entry.into());
    }
    in_catalog(&mut document, "Outlines", dictionary! { "First" => ids[0] });
    let name = |page: u32| Object::string_literal(format!("place {page}"));
    let names = [1, 2].map(|page| [name(page), whole(pages[&page]).into()]);
    let names = dictionary! { "Names" => names.concat() };
    in_catalog(&mut document, "Names", dictionary! { "Dests" => names });
    let file = bytes(document);
    let mut open = Open::<Pdf>::new(&file);
    open.edit(redaction());
    let new = Document::load_mem(&open.save(&file)).unwrap();
    for (id, (title, page, left)) in ids.into_iter().zip(entries) {
        let entry = new.get_dictionary(id).unwrap();
        let now = decode_text_string(entry.get(b"Title").unwrap());
        assert_eq!(now.unwrap(), left, "{title}");
        let action = entry.get(b"A").and_then(Object::as_dict).unwrap_or(entry);
        let place = action.get(b"D").or_else(|_| action.get(b"Dest")).unwrap();
        assert_eq!(*place, whole(new.get_pages()[&page]).into(), "{title}");
    }
}

#[test]
fn a_redaction_takes_every_attached_file_and_the_page_knows_before() {
    let ways: [(&str, fn(&mut Document, Object)); 6] = [
        ("list of files", |document, file| {
            let files = dictionary! { "Names" => vec![Object::string_literal("a"), file] };
            in_catalog(document, "Names", dictionary! { "EmbeddedFiles" => files });
            in_catalog(document, "Collection", dictionary! { "View" => "T" });
        }),
        ("document", |document, file| {
            in_catalog(document, "AF", vec![file]);
        }),
        ("page", |document, file| {
            on_page(document, 2).set("AF", vec![file]);
        }),
        ("drawing", |document, file| {
            let form = Stream::new(dictionary! { "AF" => vec![file] }, Vec::new());
            let form = document.add_object(form);
            on_page(document, 2).set(
                "Resources",
                dictionary! {
                    "XObject" => dictionary! { "Form" => form },
                },
            );
        }),
        ("note", |document, file| {
            let note = document.new_object_id();
            let popup = document.add_object(dictionary! { "Subtype" => "Popup", "Parent" => note });
            let held =
                dictionary! { "Subtype" => "FileAttachment", "FS" => file, "Popup" => popup };
            document.objects.insert(note, held.into());
            on_page(document, 2).set("Annots", vec![note.into(), popup.into()]);
        }),
        ("LibreOffice", |document, file| {
            let list = vec!["application".into(), file];
            document.trailer.set("AdditionalStreams", list);
        }),
    ];
    for (way, attach) in ways {
        let mut document = pdf_of(&[&text("secret", 260, 600), &text("second page", 72, 700)]);
        let letter = Stream::new(Dictionary::new(), b"whole letter".to_vec());
        let letter = document.add_object(letter);
        let file = document.add_object(dictionary! {
            "Type" => "Filespec", "F" => Object::string_literal("letter.txt"),
            "EF" => dictionary! { "F" => letter },
        });
        attach(&mut document, file.into());
        let file = bytes(document);
        let mut open = Open::<Pdf>::new(&file);
        assert_eq!(Pdf::snapshot(open.model())["attached"], true, "{way}");
        open.edit(redaction());
        assert_eq!(Pdf::snapshot(open.model())["attached"], false, "{way}");
        let new = open.save(&file);
        for words in ["whole letter", "letter.txt", "/Collection"] {
            assert_eq!(count(&new, words), 0, "{way}: {words}");
        }
    }
}

#[test]
fn nothing_beside_the_pages_repeats_what_a_redaction_took() {
    let ways: [(&str, usize, fn(&mut Document, Object, Object)); 7] = [
        ("description", 4, |document, secret, copy| {
            let info = document.trailer.get(b"Info").and_then(Object::as_reference);
            let info = document.get_dictionary_mut(info.unwrap()).unwrap();
            info.set("Title", secret.clone());
            info.set("Author", secret.clone());
            info.set("AAPL:Keywords", vec![secret]);
            in_catalog(document, "Metadata", copy);
        }),
        ("copies of other programs", 1, |document, _, copy| {
            let held = dictionary! { "Drawing" => copy.clone() };
            in_catalog(document, "PieceInfo", held.clone());
            on_page(document, 2).set("PieceInfo", held);
            in_catalog(document, "AcroForm", dictionary! { "XFA" => copy });
        }),
        ("structure", 1, |document, secret, _| {
            let part = dictionary! { "Type" => "StructElem", "ActualText" => secret };
            let part = document.add_object(part);
            let action = dictionary! { "S" => "GoTo", "SD" => vec![part.into()] };
            let entry = document.add_object(dictionary! {
                "Title" => Object::string_literal("public"), "SE" => part, "A" => action,
            });
            in_catalog(document, "Outlines", dictionary! { "First" => entry });
        }),
        ("names of places", 3, |document, secret, _| {
            let place = whole(document.get_pages()[&1]);
            let apart = document.add_object(secret.clone());
            let link = dictionary! { "Subtype" => "Link", "Dest" => apart };
            on_page(document, 2).set("Annots", vec![link.into()]);
            let names = dictionary! { "Names" => vec![secret, place.clone().into()] };
            in_catalog(document, "Names", dictionary! { "Dests" => names });
            in_catalog(document, "Dests", dictionary! { "secret" => place });
        }),
        ("popup and answers", 3, |document, secret, _| {
            let ids = [(); 4].map(|()| document.new_object_id());
            let area = vec![260.into(), 600.into(), 280.into(), 610.into()];
            let notes = [
                dictionary! { "Subtype" => "Text", "Contents" => secret.clone(), "Rect" => area },
                dictionary! { "Subtype" => "Text", "Contents" => secret.clone(), "IRT" => ids[2] },
                dictionary! { "Subtype" => "Text", "Contents" => secret, "IRT" => ids[0] },
                dictionary! { "Subtype" => "Popup", "Parent" => ids[0] },
            ];
            for (id, note) in ids.into_iter().zip(notes) {
                document.objects.insert(id, note.into());
            }
            on_page(document, 1).set("Annots", ids.map(Object::Reference).to_vec());
        }),
        ("page that was taken out", 2, |document, secret, copy| {
            let field = dictionary! { "Subtype" => "Widget", "V" => secret };
            let field = document.add_object(field);
            let page = document.add_object(dictionary! {
                "Type" => "Page", "Contents" => copy, "Annots" => vec![field.into()],
            });
            in_catalog(document, "OpenAction", whole(page));
            in_catalog(
                document,
                "AcroForm",
                dictionary! { "Fields" => vec![field.into()] },
            );
        }),
        ("signature", 1, |document, secret, _| {
            let signed = document.add_object(dictionary! { "Name" => secret });
            in_catalog(document, "Perms", dictionary! { "DocMDP" => signed });
        }),
    ];
    for (way, copies, repeat) in ways {
        let page = text("secret", 260, 600) + &text("public", 72, 100);
        let mut document = pdf_of(&[&page, &text("second page", 72, 700)]);
        document.catalog_mut().unwrap().remove(b"StructTreeRoot");
        let info =
            document.add_object(dictionary! { "Producer" => Object::string_literal("Scribe") });
        document.trailer.set("Info", info);
        let copy = document.add_object(Stream::new(Dictionary::new(), b"secret".to_vec()));
        let secret = Object::string_literal("secret");
        repeat(&mut document, secret, copy.into());
        document.prune_objects();
        let file = bytes(document);
        assert_eq!(count(&file, "secret"), 1 + copies, "{way}");
        let mut open = Open::<Pdf>::new(&file);
        open.edit(redaction());
        let new = open.save(&file);
        assert_eq!(count(&new, "secret"), 0, "{way}");
        assert_eq!(count(&new, "Scribe"), 1, "{way}");
        assert!(text_of(&new, 1).contains("public"), "{way}");
    }
}
