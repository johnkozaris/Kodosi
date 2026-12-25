use document::{Assets, Format as _};
use serde_json::{Value, json};

use self::testing::Open;
use crate::{Model, Plain, lines::Text};

#[path = "../../document/testing.rs"]
mod testing;

fn read(file: &str) -> Model {
    Plain::read(file.as_bytes(), &mut Assets::default()).unwrap()
}

fn saved(model: &Model, file: &str) -> String {
    String::from_utf8(Plain::write(model, file.as_bytes(), &[], &Assets::default()).unwrap())
        .unwrap()
}

fn after(file: &str, op: Value) -> String {
    let mut model = read(file);
    let change = serde_json::from_value(json!({ "kind": "ops", "ops": [op] })).unwrap();
    Plain::apply(&mut model, change, &[], &mut Assets::default()).unwrap();
    saved(&model, file)
}

#[test]
fn a_save_keeps_the_mark_and_the_line_endings_of_the_file() {
    for file in [
        "a\nb\n",
        "\u{feff}name: x\r\nlist:\r\n  - one",
        "a\r\nb\nc\n",
        "{\n  \"κλειδί\": \"日本\"\n}",
        "",
        "\u{feff}",
        "\n",
        "\u{feff}\r\n",
        "one\n\n\n",
    ] {
        assert_eq!(saved(&read(file), file), file);
    }
    for mark in ["", "\u{feff}"] {
        for newline in ["\n", "\r\n"] {
            for ending in ["", newline] {
                let file = format!("{mark}a: 1{newline}b: 2{ending}");
                assert_eq!(
                    after(
                        &file,
                        json!({ "op": "insertLines", "text": "c: 3\nd: 4\n" })
                    ),
                    format!("{mark}a: 1{newline}b: 2{newline}c: 3{newline}d: 4{ending}")
                );
            }
        }
    }
}

#[test]
fn a_replacement_finds_whole_lines_whatever_ends_them() {
    for (file, find, with, expected) in [
        (
            "alpha and more\r\nalpha\r\nbeta\r\n",
            "alpha\n",
            "one\r\ntwo\n",
            "alpha and more\r\none\r\ntwo\r\nbeta\r\n",
        ),
        (
            "a: 1\r\nport: 80",
            "port: 80\n",
            "port: 1\n",
            "a: 1\r\nport: 1",
        ),
        ("one\ntwo\n", "one\ntwo\n", "three\n", "three\n"),
        ("one\ntwo\n", "two\n", "", "one\n"),
        ("x\none\nx\nx\n", "x\n", "", "one\n"),
        ("x\nx\n", "x\n", "y\n", "y\ny\n"),
        ("one\n", "\n", "\ntwo\n", "one\ntwo\n"),
    ] {
        let op = json!({ "op": "replaceText", "find": find, "with": with, "all": true });
        assert_eq!(after(file, op), expected);
    }
}

#[test]
fn a_file_that_is_not_utf8_neither_opens_live_nor_reads() {
    assert!(Plain::opens(b"caf\xe9\n").is_err());
    assert!(Plain::read(b"caf\xe9\n", &mut Assets::default()).is_err());
    assert!(Plain::opens("\u{feff}café\n".as_bytes()).is_ok());
}

#[test]
fn outside_writes_and_the_edits_made_here_both_stay() {
    let title = |text: &str| json!({ "kind": "ops", "ops": [{ "op": "replaceLines", "from": 1, "text": text }] });
    let mut open = Open::<Plain>::new(b"title\n2\n3\n4\n5\n");
    open.edit(title("saved"));
    let disk = open.save(b"title\n2\n3\n4\n5\n");
    assert_eq!(disk, b"saved\n2\n3\n4\n5\n");
    open.edit(title("local\nnewest"));
    // The program read what was saved, and it goes on from what it wrote itself.
    let first = b"zero\nsaved\ntwo\n3\n4\n5\n6\n";
    assert!(open.outside(first));
    let text = |open: &Open<Plain>| Text::new(&open.model().doc).joined;
    assert_eq!(text(&open), "zero\nlocal\nnewest\ntwo\n3\n4\n5\n6");
    open.edit(
        json!({ "kind": "ops", "ops": [{ "op": "replaceText", "find": "two", "with": "mine" }] }),
    );
    assert!(open.outside(first));
    assert!(open.outside(b"zero\nsaved\ntwo\n3\nfour\n5\n6\n"));
    assert_eq!(text(&open), "zero\nlocal\nnewest\nmine\n3\nfour\n5\n6");
}

#[test]
fn a_program_that_writes_a_block_anew_meets_only_the_lines_that_changed_here() {
    let mut open = Open::<Plain>::new(b"a\nb\nc\nd\ne\n");
    open.edit(json!({ "kind": "ops", "ops": [
        { "op": "replaceLines", "from": 2, "text": "mine" },
        { "op": "insertLines", "after": 3, "text": "added" },
    ] }));
    assert!(open.outside(b"a\nB\nC\nD\ne\n"));
    let text = Text::new(&open.model().doc).joined;
    assert_eq!(text, "a\nB\nC\nadded\nD\ne");
}
