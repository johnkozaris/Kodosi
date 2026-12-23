use serde_json::{Value, json};

use super::*;
use crate::edit::Changes;

fn page(body: Value) -> Body {
    serde_json::from_value(body).unwrap()
}

fn strokes(ids: &[u64], row: Option<u32>) -> Value {
    let stroke = |id| json!({"id": id, "width": 8, "points": [0, 0, 0], "row": row});
    json!(ids.iter().map(stroke).collect::<Vec<_>>())
}

fn ids(ink: &Ink) -> Vec<u64> {
    ink.strokes.iter().map(|stroke| stroke.id.0).collect()
}

fn sketched(ids: &[u64]) -> Body {
    page(
        json!({"text": "![](ink:s)", "ink": {"s": {"height": 200, "strokes": strokes(ids, None)}}}),
    )
}

fn change(body: &Body, change: Value) -> Body {
    let change: Changes = serde_json::from_value(change).unwrap();
    change.apply(body.clone()).unwrap()
}

#[test]
fn what_two_devices_wrote_in_one_page_stays_and_what_one_deleted_goes() {
    for (base, mine, theirs, merged) in [
        (
            "a\n[ ] b\nc",
            "a\n[x] b\nc",
            "a\n[ ] b\nc\nd",
            "a\n[x] b\nc\nd",
        ),
        (
            "[ ] Ask Leo",
            "[x] Ask Leo",
            "[ ] Ask Leo and Ana",
            "[x] Ask Leo and Ana",
        ),
        (
            "Ask Leo",
            "[ ] Ask Leo",
            "Ask Leo today",
            "[ ] Ask Leo today",
        ),
        (
            "a\nb\nc",
            "a\nmine\nc",
            "a\ntheirs\nc",
            "a\ntheirs\nmine\nc",
        ),
        ("a\nb\nc", "a\nc", "a\nb\nc\nd", "a\nc\nd"),
        ("a\nb\nc", "a\nb changed\nc", "a\nc", "a\nb changed\nc"),
        ("a\nb\nc\nd", "a\nd", "a\nc\nd", "a\nd"),
        // A task that both added and one ticked is one task that is done.
        (
            "Today",
            "Today\n[x] Ask Leo",
            "Today\n[ ] Ask Leo",
            "Today\n[x] Ask Leo",
        ),
        (
            "Today",
            "Today\n[ ] Ask Leo",
            "Today\n[x] Ask Leo\nMore",
            "Today\n[x] Ask Leo\nMore",
        ),
    ] {
        assert_eq!(text(base, mine, theirs), merged);
    }
}

#[test]
fn erasures_and_additions_of_two_devices_never_revive_or_double_ink() {
    let some = |mask: u8| {
        (0..4)
            .filter(|i| mask & (1 << i) != 0)
            .collect::<Vec<u64>>()
    };
    let before = 0b0011;
    for left in 0..16 {
        for right in 0..16 {
            let merged = body(
                &sketched(&some(before)),
                &sketched(&some(left)),
                &sketched(&some(right)),
            );
            let mut there = ids(&merged.ink["s"]);
            there.sort_unstable();
            let stays = (before & left & right) | (!before & (left | right));
            assert_eq!(there, some(stays), "left {left:b}, right {right:b}");
        }
    }
    let merged = body(
        &sketched(&[1, 2]),
        &sketched(&[2, 3]),
        &sketched(&[1, 2, 4]),
    );
    assert_eq!(ids(&merged.ink["s"]), [2, 4, 3]);
}

#[test]
fn a_drawing_goes_with_its_line_unless_somebody_went_on_with_it() {
    let (base, gone) = (sketched(&[1, 2]), page(json!({"text": "Words"})));
    for (theirs, text, left) in [
        (base.clone(), "Words", vec![]),
        (sketched(&[2]), "Words", vec![]),
        (sketched(&[2, 3]), "Words\n![](ink:s)", vec![2, 3]),
    ] {
        for merged in [body(&base, &gone, &theirs), body(&base, &theirs, &gone)] {
            assert_eq!(merged.text, text);
            assert_eq!(merged.ink.get("s").map(ids).unwrap_or_default(), left);
        }
    }
}

#[test]
fn handwriting_follows_its_line_through_an_insert_on_another_device_and_its_undo() {
    let base = page(
        json!({"text": "Plan\nRoof", "ink": {PAGE: {"height": 200, "strokes": strokes(&[1], Some(1))}}}),
    );
    let typed = change(
        &base,
        json!({"text": {"at": 0, "remove": 0, "insert": "Studio\n"}, "ink": {PAGE: {"height": 200, "rows": [[1, 2]]}}}),
    );
    let mut written = base.clone();
    written.ink.get_mut(PAGE).unwrap().strokes =
        serde_json::from_value(strokes(&[1, 2], Some(1))).unwrap();
    for (mine, theirs) in [(&typed, &written), (&written, &typed)] {
        let mut merged = body(&base, mine, theirs);
        assert_eq!(merged.text, "Studio\nPlan\nRoof");
        assert_eq!(merged.ink[PAGE].strokes.len(), 2);
        assert!(merged.ink[PAGE].strokes.iter().all(|s| s.row == Some(2)));
        merged.replace_text(base.text.clone());
        assert_eq!(merged, written);
    }
}

#[test]
fn a_page_with_only_pen_strokes_survives_without_a_line_for_them() {
    let pen = page(json!({
        "text": "", "ink": {PAGE: {"height": 200, "strokes": strokes(&[1], Some(0)), "paper": "narrow"}}
    }));
    let typed = page(json!({"text": "\nTyped below"}));
    let merged = body(&Body::default(), &pen, &typed);
    assert_eq!((merged.text, merged.ink), (typed.text, pen.ink.clone()));
    assert!(body(&pen, &Body::default(), &pen).ink.is_empty());
}

#[test]
fn another_sketch_or_none_never_takes_pen_strokes_along() {
    let roof = |d: &str| json!({"ink": {"s": {"height": 200, "sketch": [{"d": d, "rgb": 12, "tenths": 15}]}}});
    let base = change(&sketched(&[1]), roof("M0 90L100 25"));
    let added = strokes(&[2], None)[0].clone();
    let pen = change(
        &base,
        json!({"ink": {"s": {"height": 200, "insert": [[1, added]]}}}),
    );
    assert_eq!(pen.ink["s"].sketch, base.ink["s"].sketch);
    for edit in [
        roof("M0 90L100 50"),
        json!({"ink": {"s": {"height": 200, "sketch": []}}}),
    ] {
        let revised = change(&base, edit);
        for merged in [body(&base, &revised, &pen), body(&base, &pen, &revised)] {
            assert_eq!(merged.ink["s"].sketch, revised.ink["s"].sketch);
            assert_eq!(ids(&merged.ink["s"]), [1, 2]);
        }
    }
}

#[test]
fn marks_on_a_picture_go_when_they_are_erased_or_the_picture_goes() {
    let key = "file:studio";
    let marked = |ids: &[u64]| {
        let mut picture = page(json!({
            "text": "![](file:studio)", "files": {"studio": {"name": "studio.svg", "mime": "image/svg+xml", "size": 120}}
        }));
        if !ids.is_empty() {
            let ink = json!({"height": 200, "strokes": strokes(ids, None)});
            picture
                .ink
                .insert(key.into(), serde_json::from_value(ink).unwrap());
        }
        picture
    };
    let (bare, picture, more) = (marked(&[]), marked(&[1]), marked(&[1, 2]));
    for merged in [body(&picture, &bare, &more), body(&picture, &more, &bare)] {
        assert_eq!((&merged.text, &merged.files), (&bare.text, &bare.files));
        assert_eq!(ids(&merged.ink[key]), [2]);
    }
    assert_eq!(body(&picture, &bare, &picture), bare);
    assert_eq!(body(&picture, &Body::default(), &more), Body::default());
}

#[test]
fn pages_that_two_devices_added_both_stay_and_a_removed_one_stays_removed() {
    let of = |pages: &[(&str, &str)], categories: &[&str]| -> List {
        let pages: Vec<_> = pages
            .iter()
            .map(|(id, name)| json!({"id": id, "name": name, "kind": "notes"}))
            .collect();
        serde_json::from_value(json!({"pages": pages, "categories": categories})).unwrap()
    };
    let base = of(&[("a", "Launch"), ("b", "Ideas")], &["Work", "Home"]);
    let mine = of(&[("a", "Launch week"), ("c", "Mine")], &["Work", "Garden"]);
    let theirs = of(
        &[("a", "Launch"), ("b", "Ideas"), ("d", "Theirs")],
        &["Work", "Home", "Music"],
    );
    let merged = of(
        &[("a", "Launch week"), ("c", "Mine"), ("d", "Theirs")],
        &["Work", "Music", "Garden"],
    );
    assert_eq!(list(&base, &mine, &theirs), merged);
}
