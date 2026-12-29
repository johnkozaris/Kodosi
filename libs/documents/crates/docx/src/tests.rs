use std::path::Path;

use document::{Assets, Format as _, RefusedReason};
use package::RELATIONSHIPS;
use serde_json::{Value, json};

use self::{
    office::{changed_parts, part, with},
    testing::Open,
};
use crate::{Docx, Model, Part, model::schema};

#[path = "../../package/testing.rs"]
mod office;
#[path = "../../document/testing.rs"]
mod testing;

const WORD_MAIN: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const MAIN: &str = "word/document.xml";
const LINKS: &str = "word/_rels/document.xml.rels";

/// A document with this body and one picture, rId9.
fn docx(body: &str) -> Vec<u8> {
    let new = crate::new_file(None).unwrap();
    let document = format!(
        r#"<w:document xmlns:w="{WORD_MAIN}"><w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#
    );
    let types = part(&new, "[Content_Types].xml").replace(
        "</Types>",
        r#"<Default Extension="gif" ContentType="image/gif"/></Types>"#,
    );
    let picture = format!(
        r#"<Relationship Id="rId9" Type="{RELATIONSHIPS}/image" Target="media/image1.gif"/></Relationships>"#
    );
    let links = part(&new, LINKS).replace("</Relationships>", &picture);
    let parts = [
        ("[Content_Types].xml", &*types),
        (MAIN, &document),
        (LINKS, &links),
        ("word/media/image1.gif", "GIF8 one"),
    ];
    with(&new, &parts)
}

fn drawing(id: u32, relation: &str) -> String {
    format!(
        concat!(
            r#"<w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing">"#,
            r#"<wp:extent cx="952500" cy="952500"/><wp:docPr id="{id}" name="Picture {id}"/>"#,
            r#"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
            r#"<a:blip xmlns:r="{relationships}" r:embed="{relation}"/></a:graphicData></a:graphic></wp:inline></w:drawing>"#,
        ),
        id = id,
        relationships = RELATIONSHIPS,
        relation = relation,
    )
}

fn read(file: &[u8]) -> Model {
    Docx::read(file, &mut Assets::default()).unwrap()
}

fn blocks(model: &Model) -> Vec<Value> {
    let read = Docx::read_out(model, &Part::default());
    read["blocks"].as_array().unwrap().clone()
}

fn words(model: &Model) -> Vec<String> {
    let text = |block: &Value| block["text"].as_str().unwrap().to_owned();
    blocks(model).iter().map(text).collect()
}

fn tree(model: &Model) -> Value {
    model.doc.to_json(schema())
}

/// An op that names its block by its place.
fn op(open: &Open<Docx>, mut op: Value) -> Value {
    for key in ["block", "after"] {
        if let Some(place) = op[key].as_u64() {
            op[key] = blocks(open.model())[usize::try_from(place).unwrap()]["id"].clone();
        }
    }
    json!({ "kind": "ops", "ops": [op] })
}

fn steps(steps: Value) -> Value {
    json!({ "kind": "steps", "steps": steps })
}

fn put(at: usize, node: Value) -> Value {
    json!({ "stepType": "replace", "from": at, "to": at, "slice": { "content": [node] } })
}

fn text(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

fn reworded(find: &str, with: &str) -> Value {
    json!({ "op": "replaceText", "find": find, "with": with })
}

/// A heading, a paragraph with things that the editor does not know, and a last one.
const THREE: &str = concat!(
    r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:keepNext/><w:spacing w:before="240"/></w:pPr><w:r><w:t>Title</w:t></w:r></w:p>"#,
    r#"<w:p w:rsidR="00AB"><w:r><w:rPr><w:rFonts w:ascii="Arial"/><w:b/><w:lang w:val="el-GR"/></w:rPr><w:t xml:space="preserve">bold words </w:t></w:r><w:r><w:t>and plain</w:t></w:r><w:bookmarkStart w:id="1" w:name="x"/></w:p>"#,
    r#"<w:p><w:r><w:t>Last</w:t></w:r></w:p>"#,
);

#[test]
fn an_edit_changes_its_paragraph_and_nothing_else() {
    let file = docx(THREE);
    let mut open = Open::<Docx>::new(&file);
    let unedited = Docx::write(open.model(), &file, &[], &Assets::default()).unwrap();
    assert_eq!(unedited, file);
    open.edit(op(&open, reworded("Last", "Final")));
    let new = open.save(&file);
    assert_eq!(changed_parts(&file, &new), [MAIN]);
    assert_eq!(
        part(&new, MAIN),
        part(&file, MAIN).replace("<w:t>Last", r#"<w:t xml:space="preserve">Final"#)
    );
    open.edit(op(&open, reworded("bold words", "heavy text")));
    open.edit(op(&open, reworded("Title", "Headline")));
    let style = json!({ "op": "setStyle", "block": 0, "style": "Heading2" });
    open.edit(op(&open, style));
    let xml = part(&open.save(&new), MAIN);
    assert!(xml.contains(r#"<w:pPr><w:pStyle w:val="Heading2"/><w:keepNext/><w:spacing w:before="240"/></w:pPr><w:r><w:t xml:space="preserve">Headline</w:t>"#));
    assert!(xml.contains(r#"<w:rPr><w:rFonts w:ascii="Arial"/><w:b/><w:lang w:val="el-GR"/></w:rPr><w:t xml:space="preserve">heavy text </w:t>"#));
    assert!(xml.contains(r#"<w:bookmarkStart w:id="1" w:name="x"/>"#));
}

#[test]
fn a_late_edit_never_lands_in_another_paragraph() {
    let mut open = Open::<Docx>::new(&docx(THREE));
    let typed = steps(json!([put(2, text("A "))]));
    open.edit(typed.clone());
    assert_eq!(words(open.model())[0], "TA itle");
    let quote = |open: &_, block: usize| {
        op(
            open,
            json!({ "op": "setStyle", "block": block, "style": "Quote" }),
        )
    };
    assert_eq!(open.refused(0, typed), RefusedReason::Behind);
    assert_eq!(open.refused(0, quote(&open, 0)), RefusedReason::Behind);
    assert_eq!(open.change(0, quote(&open, 2)), None);
}

#[test]
fn a_decision_keeps_one_side_of_each_tracked_change() {
    let file = docx(THREE);
    let mut open = Open::<Docx>::new(&file);
    let change = json!({
        "kind": "ops", "track": true, "author": "Agent", "ops": [reworded("Last", "Final")],
    });
    open.edit(change);
    let tracked = open.save(&file);
    let xml = part(&tracked, MAIN);
    for change in [
        r#"w:author="Agent"><w:r><w:delText xml:space="preserve">Last</w:delText></w:r></w:del>"#,
        r#"w:author="Agent"><w:r><w:t xml:space="preserve">Final</w:t></w:r></w:ins>"#,
    ] {
        assert!(xml.contains(change), "{xml}");
    }
    for (decision, kept) in [("acceptChanges", "Final"), ("rejectChanges", "Last")] {
        let mut open = Open::<Docx>::new(&tracked);
        open.edit(op(&open, json!({ "op": decision })));
        let decided = part(&open.save(&tracked), MAIN);
        let left = format!(r#"<w:p><w:r><w:t xml:space="preserve">{kept}</w:t></w:r></w:p>"#);
        assert!(decided.contains(&left), "{decided}");
    }
}

#[test]
fn any_text_saves_a_file_that_opens_whatever_prefix_the_document_uses() {
    for body in [
        "<m:body/>",
        "<m:body></m:body>",
        "<m:body><m:sectPr/></m:body>",
    ] {
        let xml = format!(r#"<m:document xmlns:m="{WORD_MAIN}">{body}</m:document>"#);
        let file = with(&docx(""), &[(MAIN, &xml)]);
        let mut open = Open::<Docx>::new(&file);
        // XML cannot hold a page break or an escape character of a terminal.
        let pasted = "End of page 1\u{c}Page 2 \u{1b}[1mbold\u{1b}[0m\u{b}";
        open.edit(op(
            &open,
            json!({ "op": "insertParagraph", "text": pasted }),
        ));
        let again = read(&open.save(&file));
        assert_eq!(words(&again), ["", "End of page 1Page 2 [1mbold[0m"]);
    }
}

#[test]
fn a_run_with_words_and_pictures_keeps_each_once_through_saves() {
    let body = format!(
        r#"<w:p><w:r w:rsidR="00AB"><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Figure 1: </w:t>{}{}</w:r></w:p>"#,
        drawing(1, "rId9"),
        drawing(2, "rId9")
    );
    let mut file = docx(&body);
    let mut open = Open::<Docx>::new(&file);
    for style in ["Caption", "Normal"] {
        open.edit(op(
            &open,
            json!({ "op": "setStyle", "block": 0, "style": style }),
        ));
        file = open.save(&file);
        open = Open::new(&file);
    }
    let xml = part(&file, MAIN);
    assert_eq!(xml.matches("Figure 1: ").count(), 1);
    assert_eq!(xml.matches("<w:drawing>").count(), 2);
    assert!(xml.contains(r#"<w:r w:rsidR="00AB"><w:rPr><w:b/></w:rPr><w:drawing>"#));
}

#[test]
fn a_pasted_empty_cell_keeps_a_paragraph_when_saved() {
    let file = docx("<w:p><w:r><w:t>ab</w:t></w:r></w:p>");
    let mut open = Open::<Docx>::new(&file);
    // A clipboard slice from another schema can leave its first cell without a block.
    let paragraph =
        |text: &str| json!({"type":"paragraph","content":[{"type":"text","text":text}]});
    let row = json!({"type":"tableRow","content":[
        {"type":"tableCell"}, {"type":"tableCell","content":[paragraph("two")]}
    ]});
    open.edit(steps(json!([{
        "stepType":"replaceAround", "from":2, "to":4, "gapFrom":2, "gapTo":3, "insert":13,
        "slice":{"openStart":1,"content":[paragraph("one"), {"type":"table","content":[row]}]}
    }])));
    let saved = open.save(&file);
    let xml = part(&saved, MAIN);
    let document = roxmltree::Document::parse(&xml).unwrap();
    let empty = document
        .descendants()
        .find(|n| n.has_tag_name((WORD_MAIN, "tc")))
        .unwrap();
    assert!(empty.children().any(|n| n.has_tag_name((WORD_MAIN, "p"))));
    let cells = &tree(&read(&saved))["content"][1]["content"][0]["content"];
    assert_eq!(cells[0]["content"][0]["type"], "paragraph");
    assert_eq!(cells[1]["content"][0]["content"][0]["text"], "twob");
}

const MERGED: &str = concat!(
    r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="6000"/></w:tblGrid>"#,
    r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge w:val="restart"/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>"#,
    r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>"#,
    r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>"#,
    r#"<w:tr><w:tblPrEx><w:jc w:val="center"/></w:tblPrEx><w:trPr><w:cantSplit/></w:trPr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl><w:p/>"#,
);

#[test]
fn a_table_that_lost_a_row_and_got_a_column_still_fits_together() {
    let file = docx(MERGED);
    let mut open = Open::<Docx>::new(&file);
    let mut table = tree(open.model())["content"][0].clone();
    let rows = table["content"].as_array_mut().unwrap();
    // The row where the merged cell started goes.
    rows.remove(0);
    rows[0]["content"][0]["attrs"]["merged"] = json!(false);
    for row in &mut rows[..2] {
        let cell = json!({ "type": "tableCell", "content": [{ "type": "paragraph" }] });
        row["content"].as_array_mut().unwrap().push(cell);
    }
    rows[2]["content"][0]["attrs"]["span"] = json!(3);
    let end = open.model().doc.content().children()[0].node_size();
    open.edit(steps(json!([
        { "stepType": "replace", "from": 0, "to": end, "slice": { "content": [table] } },
    ])));
    let xml = part(&open.save(&file), MAIN);
    let width = r#"<w:gridCol w:w="3000"/>"#.repeat(3);
    for expected in [
        &*format!("<w:tblGrid>{width}</w:tblGrid><w:tr><w:tc>"),
        r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge w:val="restart"/></w:tcPr>"#,
        r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge/></w:tcPr>"#,
        r#"<w:tr><w:tblPrEx><w:jc w:val="center"/></w:tblPrEx><w:trPr><w:cantSplit/></w:trPr><w:tc><w:tcPr><w:gridSpan w:val="3"/></w:tcPr>"#,
    ] {
        assert!(xml.contains(expected), "{xml}");
    }
}

#[test]
fn a_link_leads_to_its_own_address() {
    let file = docx(THREE);
    let mut open = Open::<Docx>::new(&file);
    // The relation that it names is the one of the picture.
    let link =
        json!({ "type": "link", "attrs": { "href": "https://example.com/", "relation": "rId9" } });
    open.edit(steps(
        json!([{ "stepType": "addMark", "from": 1, "to": 6, "mark": link }]),
    ));
    let new = open.save(&file);
    assert_eq!(changed_parts(&file, &new), [LINKS, MAIN]);
    let mark = &tree(&read(&new))["content"][0]["content"][0]["marks"][0]["attrs"];
    assert_eq!(mark["href"], "https://example.com/");
    assert_ne!(mark["relation"], "rId9");

    // Word keeps the place within a page and more beside the address. A new address goes without them.
    let id = mark["relation"].as_str().unwrap();
    let start = format!(r#"<w:hyperlink xmlns:r="{RELATIONSHIPS}" r:id="{id}""#);
    let more = r#" w:anchor="part" w:tooltip="Read &quot;it&quot;" w:history="1">"#;
    let xml = part(&new, MAIN);
    assert!(xml.contains(&format!("{start}>")), "{xml}");
    let file = with(
        &new,
        &[(
            MAIN,
            &xml.replace(&start, &format!("{start}{}", more.trim_end_matches('>'))),
        )],
    );
    let mut open = Open::<Docx>::new(&file);
    open.edit(steps(json!([put(2, text("new "))])));
    let new = open.save(&file);
    assert!(part(&new, MAIN).contains(&format!("{start}{more}")));
    let mark = &tree(&read(&new))["content"][0]["content"][0]["marks"][0];
    assert_eq!(mark["attrs"]["href"], "https://example.com/#part");
    let mut other = mark.clone();
    other["attrs"]["href"] = json!("https://example.com/other");
    open.edit(steps(json!([
        { "stepType": "addMark", "from": 1, "to": 10, "mark": other },
    ])));
    let xml = part(&open.save(&new), MAIN);
    assert!(!xml.contains("tooltip"), "{xml}");
}

#[test]
fn a_change_that_the_file_cannot_hold_or_only_the_host_makes_is_refused_as_a_whole() {
    let mut open = Open::<Docx>::new(&docx(THREE));
    let raw = |raw: Value| {
        put(
            1,
            json!({ "type": "inlineOpaque", "attrs": { "raw": raw } }),
        )
    };
    let unknown = json!("0123456789abcdef");
    let picture = json!({
        "type": "image", "attrs": { "asset": null, "width": 9, "height": 9, "raw": null },
    });
    let link = json!({ "type": "link", "attrs": { "href": null, "relation": null } });
    let empty = json!({ "type": "paragraph" });
    let wide = json!({ "type": "tableCell", "attrs": { "span": 1001 }, "content": [empty] });
    let wide = json!({ "type": "table", "content": [{ "type": "tableRow", "content": [wide] }] });
    for change in [
        steps(json!([put(1, picture.clone())])),
        steps(json!([put(1, text("fine ")), put(1, picture)])),
        steps(json!([raw(json!(null))])),
        steps(json!([raw(unknown.clone())])),
        steps(json!([{ "stepType": "addMark", "from": 1, "to": 5, "mark": link }])),
        steps(json!([{ "stepType": "attr", "pos": 0, "attr": "props", "value": unknown }])),
        steps(
            json!([put(1, text("fine ")), { "stepType": "attr", "pos": 0, "attr": "indent", "value": ["30"] }]),
        ),
        steps(json!([put(0, wide)])),
        steps(json!([put(1, json!({ "type": "video" }))])),
        // These come only with a write of another program.
        json!({ "kind": "steps", "steps": [], "keep": { "0123456789abcdef": "<w:p/>" } }),
        json!({ "kind": "steps", "steps": [], "sources": { "1": "<w:p/>" } }),
    ] {
        assert_eq!(open.refused(0, change), RefusedReason::Invalid);
    }
}

fn paragraph(word: &str) -> String {
    match word {
        "" => "<w:p/>".to_owned(),
        // Word gives each paragraph an attribute of its own.
        word => format!(r#"<w:p w:rsidR="00AB"><w:r><w:t>{word}</w:t></w:r></w:p>"#),
    }
}

/// A file with these paragraphs, which a slash divides.
fn word_file(text: &str) -> Vec<u8> {
    docx(&text.split('/').map(paragraph).collect::<String>())
}

#[test]
fn what_word_writes_and_what_was_written_here_both_stay() {
    let gamma = || reworded("Gamma", "Mine");
    let beta = || reworded("Beta", "Beta here");
    let deleted = |block: usize| json!({ "op": "deleteBlock", "block": block });
    for (here, written, expected) in [
        (
            gamma(),
            "Intro/Alpha/Beta 2/Added/Gamma",
            "Intro/Alpha/Beta 2/Added/Mine",
        ),
        // The same paragraph changed on both sides.
        (
            beta(),
            "Alpha/Beta there/Gamma",
            "Alpha/Beta here/Beta there/Gamma",
        ),
        (
            beta(),
            "Alpha 2/Beta 2/Gamma 2",
            "Alpha 2/Beta here/Beta 2/Gamma 2",
        ),
        (beta(), "Alpha/Beta here/Gamma", "Alpha/Beta here/Gamma"),
        (beta(), "Alpha/Gamma", "Alpha/Beta here/Gamma"),
        (
            deleted(1),
            "Alpha/Beta there/Gamma",
            "Alpha/Beta there/Gamma",
        ),
        // A paragraph that Word adds beside one that went here.
        (deleted(0), "Alpha/Added/Beta/Gamma", "Added/Beta/Gamma"),
        (deleted(1), "Alpha/Beta/Added/Gamma", "Alpha/Added/Gamma"),
        (deleted(2), "Alpha/Beta/Gamma/Added", "Alpha/Beta/Added"),
    ] {
        let mut open = Open::<Docx>::new(&word_file("Alpha/Beta/Gamma"));
        open.edit(op(&open, here));
        assert!(open.outside(&word_file(written)));
        assert_eq!(words(open.model()).join("/"), expected);
        let new = open.save(&word_file(written));
        assert_eq!(words(&read(&new)).join("/"), expected);
        // What Word wrote is there as Word wrote it.
        let xml = part(&new, MAIN);
        for word in written.split('/').filter(|word| *word != "Beta here") {
            let stays = expected.split('/').any(|kept| kept == word);
            assert_eq!(xml.contains(&paragraph(word)), stays, "{word}");
        }
    }
    // Word goes on from what it wrote itself, and knows nothing of the paragraph from here.
    let mut open = Open::<Docx>::new(&word_file("Alpha/Beta/Gamma"));
    let added = json!({ "op": "insertParagraph", "after": 0, "text": "Local" });
    open.edit(op(&open, added));
    for written in ["Alpha/Beta 1/Gamma", "Alpha/Beta 1/Gamma 2"] {
        assert!(open.outside(&word_file(written)));
    }
    assert_eq!(words(open.model()).join("/"), "Alpha/Local/Beta 1/Gamma 2");
    // Empty paragraphs are all alike, and only one of them got words here.
    let mut open = Open::<Docx>::new(&word_file("/Alpha/"));
    open.edit(steps(json!([put(10, text("Typed"))])));
    assert!(open.outside(&word_file("//Alpha/")));
    assert_eq!(words(open.model()).join("/"), "//Alpha/Typed");
}

#[test]
fn a_picture_that_stays_here_is_the_same_after_word_numbered_the_pictures_again() {
    let shown = |text: &str, relation: &str| {
        format!(
            "<w:p><w:r><w:t>{text}</w:t></w:r><w:r>{}</w:r></w:p>",
            drawing(1, relation)
        )
    };
    let picture = |model: &Model, block: usize| {
        tree(model)["content"][block]["content"][1]["attrs"]["asset"].clone()
    };
    let mut open = Open::<Docx>::new(&docx(&shown("Ours", "rId9")));
    let ours = picture(open.model(), 0);
    open.edit(op(&open, reworded("Ours", "Typed")));
    let file = docx(&(shown("Theirs", "rId9") + &shown("Ours", "rId10")));
    let second = format!(
        r#"<Relationship Id="rId10" Type="{RELATIONSHIPS}/image" Target="media/image2.gif"/></Relationships>"#
    );
    let links = part(&file, LINKS).replace("</Relationships>", &second);
    let parts = [
        (LINKS, &*links),
        ("word/media/image1.gif", "GIF8 two"),
        ("word/media/image2.gif", "GIF8 one"),
    ];
    let file = with(&file, &parts);
    assert!(open.outside(&file));
    let new = open.save(&file);
    changed_parts(&file, &new);
    let after = read(&new);
    assert_eq!(words(&after), ["Typed", "Theirs", "Ours"]);
    assert_eq!(picture(&after, 0), ours);
    assert_ne!(picture(&after, 1), ours);
    assert_eq!(picture(&after, 2), ours);
}

#[test]
fn the_view_has_what_the_file_takes_from_here() {
    let starts: Vec<&[u8]> = crate::write::PICTURES
        .iter()
        .map(|(start, _)| *start)
        .collect();
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../views/docx/src/generated/writable.ts"
    );
    let text = format!(
        "// This file was generated from documents/crates/docx. Do not edit this file manually.\n\nexport const MOST_SPAN = {};\nexport const PICTURE_STARTS = {};\n",
        crate::writable::MOST_SPAN,
        serde_json::to_string(&starts).unwrap()
    );
    if std::fs::read_to_string(file).ok().as_deref() == Some(text.as_str()) {
        return;
    }
    std::fs::create_dir_all(Path::new(file).parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
    panic!("the view had old rules of the file; they are written again in {file}, for this commit");
}
