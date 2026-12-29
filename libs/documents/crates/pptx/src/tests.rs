use document::{Assets, Format as _, RefusedReason};
use package::RELATIONSHIPS;
use serde_json::{Value, json};

use self::{
    office::{changed_parts, part, with},
    testing::Open,
};
use crate::{Part, Pptx, blank::slide_xml};

#[path = "../../package/testing.rs"]
mod office;
#[path = "../../document/testing.rs"]
mod testing;

const SLIDE: &str = "ppt/slides/slide1.xml";
const LINKS: &str = "ppt/slides/_rels/slide1.xml.rels";
/// A title, a box, a group, a table and a chart as PowerPoint writes them, with things that the editor does
/// not know.
const SHAPES: &str = concat!(
    r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr/>"#,
    r#"<p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" b="1" dirty="0"/><a:t>First</a:t></a:r><a:endParaRPr lang="en-US"/></a:p></p:txBody></p:sp>"#,
    r#"<p:sp><p:nvSpPr><p:cNvPr id="3" name="Box"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr bwMode="auto"><a:xfrm><a:off x="3" y="3"/><a:ext cx="300" cy="300"/></a:xfrm>"#,
    r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></p:spPr></p:sp>"#,
    r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="5" name="Group"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>"#,
    r#"<p:grpSpPr><a:xfrm><a:off x="5" y="5"/><a:ext cx="500" cy="500"/><a:chOff x="60" y="60"/><a:chExt cx="500" cy="500"/></a:xfrm></p:grpSpPr>"#,
    r#"<p:sp><p:nvSpPr><p:cNvPr id="6" name="Inner"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="60" y="60"/><a:ext cx="500" cy="500"/></a:xfrm></p:spPr></p:sp></p:grpSp>"#,
    r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="7" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>"#,
    r#"<p:xfrm><a:off x="7" y="7"/><a:ext cx="700" cy="700"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table">"#,
    r#"<a:tbl><a:tblGrid><a:gridCol w="700"/></a:tblGrid><a:tr h="700"><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>cell</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#,
    r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="8" name="Chart"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>"#,
    r#"<p:xfrm><a:off x="8" y="8"/><a:ext cx="800" cy="800"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart">"#,
    r#"<c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId9"/></a:graphicData></a:graphic></p:graphicFrame>"#,
);

/// Two slides. The first one has the shapes.
fn deck() -> Vec<u8> {
    let file = crate::new_file(Some("# First\n# Second")).unwrap();
    let chart = format!(
        r#"<Relationship Id="rId9" Type="{RELATIONSHIPS}/chart" Target="../charts/chart1.xml"/></Relationships>"#
    );
    let links = part(&file, LINKS).replace("</Relationships>", &chart);
    let parts = [
        (SLIDE, &*slide_xml(SHAPES)),
        (LINKS, &links),
        ("ppt/charts/chart1.xml", "<chart/>"),
    ];
    with(&file, &parts)
}

fn ops(ops: Value) -> Value {
    json!({ "kind": "ops", "ops": ops })
}

fn typed(node: Value) -> Value {
    json!({ "stepType": "replace", "from": 1, "to": 1, "slice": { "content": [node] } })
}

fn title(steps: Value) -> Value {
    json!({ "kind": "text", "slide": "256", "shape": "2", "steps": steps })
}

/// The slides as an agent reads them: their ids and the words of their shapes.
fn words(open: &Open<Pptx>) -> Vec<(String, Vec<String>)> {
    let read = Pptx::read_out(open.model(), &Part::default());
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let slides = read["slides"].as_array().unwrap().iter();
    slides
        .map(|slide| {
            let shapes = slide["shapes"].as_array().unwrap().iter();
            (
                text(&slide["id"]),
                shapes.map(|shape| text(&shape["text"])).collect(),
            )
        })
        .collect()
}

#[test]
fn an_edit_changes_its_shapes_and_nothing_else() {
    let file = deck();
    let mut open = Open::<Pptx>::new(&file);
    let unedited = Pptx::write(open.model(), &file, &[], &Assets::default()).unwrap();
    assert_eq!(unedited, file);
    let moved = |shape: &str| json!({ "op": "moveShape", "slide": "256", "shape": shape, "x": 1.0, "y": 2.0 });
    open.edit(ops(json!([
        moved("3"),
        moved("5"),
        moved("7"),
        moved("8"),
        { "op": "setFill", "slide": "256", "shape": "3", "color": "00FF00" },
        { "op": "replaceText", "find": "First", "with": "Opening" },
    ])));
    let new = open.save(&file);
    assert_eq!(changed_parts(&file, &new), [SLIDE]);
    let mut expected = part(&file, SLIDE)
        .replace("First", "Opening")
        .replace("FF0000", "00FF00");
    for shape in [3, 5, 7, 8] {
        let place = format!(r#"<a:off x="{shape}" y="{shape}"/>"#);
        expected = expected.replace(&place, r#"<a:off x="12700" y="25400"/>"#);
    }
    assert_eq!(part(&new, SLIDE), expected);

    // An undo brings a removed group back as it was moved.
    let group = Pptx::snapshot(open.model())["slides"][0]["shapes"][2].clone();
    open.edit(ops(
        json!([{ "op": "removeShape", "slide": "256", "shape": "5" }]),
    ));
    let without = open.save(&new);
    assert!(!part(&without, SLIDE).contains("grpSp>"));
    open.edit(json!({ "kind": "addShape", "slide": "256", "shape": group }));
    let back = part(&open.save(&without), SLIDE);
    let start = expected.find("<p:nvGrpSpPr><p:cNvPr id=\"5\"").unwrap();
    let end = expected.find("</p:grpSp>").unwrap();
    assert!(back.contains(&expected[start..end]), "{back}");
}

#[test]
fn undo_restores_the_words_of_a_box_after_the_file_reopened() {
    let file = deck();
    let body = r#"<p:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="fr"/><a:t>Bonjour</a:t></a:r></a:p></p:txBody>"#;
    let slide =
        part(&file, SLIDE).replacen("</p:spPr></p:sp>", &format!("</p:spPr>{body}</p:sp>"), 1);
    let file = with(&file, &[(SLIDE, &slide)]);
    let mut open = Open::<Pptx>::new(&file);
    let shape = Pptx::snapshot(open.model())["slides"][0]["shapes"][1].clone();
    open.edit(json!({ "kind": "removeShape", "slide": "256", "shape": "3" }));
    let without = open.save(&file);
    let mut reopened = Open::<Pptx>::new(&without);
    reopened.edit(json!({ "kind": "addShape", "slide": "256", "shape": shape }));
    let back = reopened.save(&without);
    assert!(
        words(&Open::<Pptx>::new(&back))[0]
            .1
            .contains(&"Bonjour".to_owned())
    );
}

#[test]
fn a_new_slide_has_its_parts_and_a_removed_one_leaves_none() {
    let file = deck();
    let mut open = Open::<Pptx>::new(&file);
    open.edit(ops(json!([
        { "op": "addSlide", "after": "256" },
        { "op": "moveSlide", "slide": "257" },
    ])));
    open.edit(ops(json!([
        {
            "op": "addTextBox", "slide": "258", "text": "By an agent",
            "x": 1, "y": 1, "width": 9, "height": 9,
        },
    ])));
    // The editor draws a box on a slide of its own.
    open.edit(json!({ "kind": "addSlide", "slide": "734017113", "position": 9.0 }));
    let mut drawn = box_of("402193877");
    drawn["text"]["content"][0]["content"][0]["text"] = json!("By Ana");
    open.edit(json!({ "kind": "addShape", "slide": "734017113", "shape": drawn }));
    let new = open.save(&file);
    assert_eq!(
        changed_parts(&file, &new),
        [
            "[Content_Types].xml",
            "ppt/_rels/presentation.xml.rels",
            "ppt/presentation.xml",
            "ppt/slides/_rels/slide5.xml.rels",
            "ppt/slides/_rels/slide6.xml.rels",
            "ppt/slides/slide5.xml",
            "ppt/slides/slide6.xml",
        ]
    );
    let read = words(&Open::new(&new));
    assert_eq!(read, words(&open));
    let order: Vec<_> = read.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(order, ["257", "256", "258", "734017113"]);
    assert_eq!(read[2].1, ["By an agent"]);
    assert_eq!(read[3].1, ["By Ana"]);

    open.edit(ops(json!([{ "op": "removeSlide", "slide": "256" }])));
    let gone = open.save(&new);
    assert_eq!(
        changed_parts(&new, &gone),
        [
            "[Content_Types].xml",
            "ppt/_rels/presentation.xml.rels",
            "ppt/presentation.xml",
            LINKS,
            SLIDE,
        ]
    );
    assert_eq!(words(&Open::new(&gone)), words(&open));
}

#[test]
fn a_batch_goes_on_from_its_own_words_and_a_late_one_leaves_newer_words_alone() {
    let mut open = Open::<Pptx>::new(&deck());
    let replaced =
        |find: &str, with: &str| json!({ "op": "replaceText", "find": find, "with": with });
    let set = |text: &str| json!({ "op": "setText", "slide": "256", "shape": "2", "text": text });
    open.edit(ops(json!([replaced("F", "🌿 F"), replaced("st", "st!")])));
    assert_eq!(words(&open)[0].1[0], "🌿 First!");
    open.edit(ops(json!([set("Plan for Q3")])));
    let late = open.refused(1, ops(json!([set("Second")])));
    assert_eq!(late, RefusedReason::Behind);
    let late = open.refused(
        1,
        title(json!([typed(json!({ "type": "text", "text": "x" }))])),
    );
    assert_eq!(late, RefusedReason::Behind);
    assert_eq!(open.change(1, ops(json!([replaced("Q3", "Q4")]))), None);
    assert_eq!(words(&open)[0].1[0], "Plan for Q4");
}

#[test]
fn an_outside_write_brings_what_a_later_edit_needs_to_save() {
    let file = deck();
    let mut open = Open::<Pptx>::new(&file);
    open.edit(ops(
        json!([{ "op": "moveShape", "slide": "256", "shape": "3", "x": 1.0, "y": 2.0 }]),
    ));
    let italic = part(&file, SLIDE).replace(r#"b="1" dirty"#, r#"b="1" i="1" dirty"#);
    let written = with(&file, &[(SLIDE, &italic)]);
    assert!(open.outside(&written));
    open.edit(title(json!([typed(
        json!({ "type": "text", "text": "The " })
    )])));
    let new = open.save(&written);
    assert_eq!(
        part(&new, SLIDE),
        italic
            .replace(r#"<a:off x="3" y="3"/>"#, r#"<a:off x="12700" y="25400"/>"#)
            .replace(
                r#"<a:r><a:rPr lang"#,
                r#"<a:r><a:t>The </a:t></a:r><a:r><a:rPr lang"#
            )
    );
}

#[test]
fn an_outside_write_and_an_edit_from_here_both_stay_unless_they_meet() {
    let file = deck();
    let slide = part(&file, SLIDE);
    let written = |from: &str, to: &str| with(&file, &[(SLIDE, &slide.replace(from, to))]);
    let reworded = written(">First<", ">Theirs<");
    let moved = written(r#"<a:off x="3" y="3"/>"#, r#"<a:off x="9" y="9"/>"#);
    let on_box = |op: &str, more: Value| {
        let mut op = json!({ "op": op, "slide": "256", "shape": "3" });
        op.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        ops(json!([op]))
    };
    let typing = title(json!([typed(
        json!({ "type": "text", "text": "The very " })
    )]));
    let moving = on_box("moveShape", json!({ "x": 1.0, "y": 2.0 }));
    for (here, there, meet) in [
        (typing.clone(), &reworded, true),
        (typing, &moved, false),
        (moving.clone(), &reworded, false),
        (moving, &moved, true),
        (
            on_box("setFill", json!({ "color": "00FF00" })),
            &moved,
            false,
        ),
        (on_box("removeShape", json!({})), &moved, true),
        (
            ops(json!([{ "op": "removeSlide", "slide": "256" }])),
            &reworded,
            true,
        ),
        (
            ops(json!([{ "op": "moveSlide", "slide": "257" }])),
            &reworded,
            false,
        ),
    ] {
        let mut open = Open::<Pptx>::new(&file);
        open.edit(here.clone());
        assert_eq!(open.outside(there), !meet, "{here}");
        // As if the edit had been made in the written file, or as if nothing had been written.
        let mut expected = Open::<Pptx>::new(if meet { &file } else { there });
        expected.edit(here);
        let apart = Pptx::compare(open.model(), expected.model());
        assert!(apart.is_empty(), "{apart:?}");
    }
}

#[test]
fn an_older_copy_from_another_program_takes_back_no_newer_paragraph() {
    let file = crate::new_file(Some("# Plan\n- one\n- two\n- three")).unwrap();
    let written =
        |from: &str, to: &str| with(&file, &[(SLIDE, &part(&file, SLIDE).replace(from, to))]);
    let mut open = Open::<Pptx>::new(&file);
    open.edit(ops(
        json!([{ "op": "replaceText", "find": "one", "with": "mine" }]),
    ));
    open.save(&file);
    // The program had read the file before that. Someone has to choose now.
    assert!(!open.outside(&written(">three<", ">theirs<")));
    assert!(words(&open)[0].1.contains(&"mine\ntwo\nthree".to_owned()));
}

fn box_of(id: &str) -> Value {
    json!({
        "id": id,
        "name": "Text box",
        "kind": "shape",
        "x": 1000,
        "y": 1000,
        "width": 3000,
        "height": 900,
        "geometry": "rect",
        "text": {
            "type": "doc",
            "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "Note" }] }],
        },
    })
}

#[test]
fn a_change_that_the_file_cannot_hold_or_only_the_host_makes_is_refused_as_a_whole() {
    let mut open = Open::<Pptx>::new(&deck());
    let unknown = "0123456789abcdef";
    let run = json!([{ "type": "run", "attrs": { "props": unknown } }]);
    let nameless = typed(json!({ "type": "inlineOpaque", "attrs": { "raw": null } }));
    let pieces = json!({ unknown: "<a:rPr/>" });
    let with_pieces = |mut change: Value| {
        change["keep"] = pieces.clone();
        change
    };
    let slide = |id: &str| json!({ "kind": "addSlide", "slide": id, "position": 2.0 });
    let shape = |shape: Value| json!({ "kind": "addShape", "slide": "256", "shape": shape });
    let other = |field: &str, value: Value| {
        let mut other = box_of("9");
        other[field] = value;
        shape(other)
    };
    let mut copied = Pptx::snapshot(open.model())["slides"][0]["shapes"][1].clone();
    copied["id"] = json!("13");
    let mut stray = box_of("11");
    stray["source"] = json!(unknown);
    stray["geometry"] = json!("ellipse");
    let mut styled = box_of("12");
    styled["text"]["content"][0]["content"][0]["marks"] = run.clone();
    let fields =
        |fields: Value| json!({ "kind": "shape", "slide": "256", "shape": "3", "fields": fields });
    let group = |changes: Value| json!({ "kind": "group", "changes": changes });
    for change in [
        // Ids and numbers that PowerPoint does not take.
        slide("5c1f0d8e-0b6e-4f39-9d3c-1d0e2b7c9a41"),
        slide("255"),
        slide("2147483648"),
        shape(box_of("9e0a2c44-77b1-4c63-a1f5-0f6d4e2b8c13")),
        fields(json!({ "width": -1 })),
        fields(json!({ "rotation": 3_000_000_000_i64 })),
        // Pieces of the file that are not there, or that are something else.
        title(json!([nameless])),
        title(json!([typed(
            json!({ "type": "inlineOpaque", "attrs": { "raw": unknown } })
        )])),
        title(json!([typed(
            json!({ "type": "text", "text": "x", "marks": run })
        )])),
        title(json!([{ "stepType": "attr", "pos": 0, "attr": "props", "value": unknown }])),
        title(json!([typed(json!({ "type": "video" }))])),
        shape(stray),
        shape(copied),
        shape(styled),
        // What a new shape cannot be, and what the file takes no change of.
        other("asset", json!("ab".repeat(32))),
        other("placeholder", json!("title:0")),
        other("geometry", json!("bogus")),
        other("fill", json!("red")),
        fields(json!({ "fill": "red" })),
        fields(json!({ "fill": null })),
        fields(json!({ "line": "FF0000" })),
        fields(json!({ "order": 3 })),
        ops(json!([{ "op": "setFill", "slide": "256", "shape": "3", "color": "red" }])),
        // Pieces come only with a write of another program.
        with_pieces(title(json!([]))),
        with_pieces(shape(box_of("9"))),
        // The rest of a batch does not go in either.
        group(json!([fields(json!({ "x": 0 })), title(json!([nameless]))])),
        group(json!([
            fields(json!({ "x": 0 })),
            fields(json!({ "fill": null }))
        ])),
        ops(json!([
            { "op": "setText", "slide": "256", "shape": "2", "text": "Updated" },
            { "op": "replaceText", "find": "", "with": "x" },
        ])),
    ] {
        assert_eq!(open.refused(0, change), RefusedReason::Invalid);
    }
}
