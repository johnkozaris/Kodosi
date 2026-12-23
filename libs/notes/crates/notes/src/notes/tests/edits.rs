use super::*;
use crate::{book::PAGES, contract::MOST_PAGES, notes::leaves::MOST_UNIT_BYTES};

#[test]
fn two_views_that_write_at_once_keep_both_writings_and_double_none() {
    let mut device = Device::new();
    device.open("b", TODAY);
    device.write("page:ideas", "One");
    let of_b = device.edit("b", "page:ideas", &whole("One", "One\nfrom b"));
    let of_a = device.edit("v", "page:ideas", &whole("One", "One coupon"));
    let answer = device.send(&of_b);
    assert_eq!(answer[1]["type"], "leaf", "the other view hears it too");
    let answer = device.send(&of_a);
    assert_eq!(answer[0]["body"]["text"], "One coupon\nfrom b");
    // The view wrote on before it heard what its last edit became.
    let mut on = device.edit(
        "v",
        "page:ideas",
        &json!({"text": {"at": 10, "remove": 0, "insert": " each"}}),
    );
    on["base"] = json!({"after": of_a["seq"]});
    device.send(&on);
    assert_eq!(device.text("page:ideas"), "One coupon each\nfrom b");
}

#[test]
fn what_a_view_says_about_a_state_that_nobody_knows_removes_nothing() {
    let mut device = Device::new();
    device.list("v", 1, &["ideas"]);
    device.write("page:ideas", "kept\nalso kept");
    for (name, unknown) in [("base", json!(9)), ("epoch", json!("another run"))] {
        let mut edit = device.edit("v", "page:ideas", &whole("kept\nalso kept", "long ago"));
        edit[name] = unknown;
        let answer = device.send(&edit).swap_remove(0);
        assert_eq!(
            (&answer["type"], &answer["full"], &answer["seen"]),
            (&json!("refused"), &json!(false), &json!(1))
        );
    }
    device.list("v", 9, &["other"]);
    assert_eq!(device.listed(), ["other", "ideas"]);
    assert_eq!(device.text("page:ideas"), "kept\nalso kept");
}

#[test]
fn two_views_that_both_add_the_last_note_that_fits_keep_both() {
    let mut device = Device::new();
    let ids: Vec<_> = (1..MOST_PAGES).map(|n| n.to_string()).collect();
    let ids: Vec<_> = ids.iter().map(String::as_str).collect();
    device.list("v", 1, &ids);
    let base = device.notes.past.rev(PAGES);
    device.list("v", base, &[&["mine"], ids.as_slice()].concat());
    device.list("w", base, &[&["theirs"], ids.as_slice()].concat());
    for added in ["mine", "theirs"] {
        assert!(device.listed().contains(&added));
    }
}

#[test]
fn a_repeated_delete_cannot_cut_the_next_character_even_after_a_restart() {
    let mut device = Device::new();
    let leaf = "page:ideas";
    let before = format!("A🖊Z{}", "p".repeat(300 * 1024));
    device.put(
        leaf,
        Body {
            text: before.clone(),
            ..Body::default()
        },
    );
    let cut = |device: &Device, at, remove| {
        device.edit(
            "v",
            leaf,
            &json!({"text": {"at": at, "remove": remove, "insert": ""}}),
        )
    };
    let (half, delete) = (cut(&device, 2, 1), cut(&device, 1, 2));
    assert_eq!(device.send(&half)[0]["full"], true);
    assert_eq!(device.text(leaf), before);
    device.send(&delete);
    device.open("other", TODAY);
    let new = device.edit(
        "other",
        leaf,
        &json!({"text": {"at": 1, "remove": 0, "insert": "new"}}),
    );
    device.send(&new);
    let after = before.replace('🖊', "new");
    let answer = device.send(&delete).swap_remove(0);
    assert_eq!(
        (&answer["type"], &answer["body"]["text"]),
        (&json!("saved"), &json!(after))
    );
    device.restart();
    let answer = device.send(&delete).swap_remove(0);
    assert_eq!(
        (&answer["type"], &answer["seen"]),
        (&json!("refused"), &json!(delete["seq"]))
    );
    assert_eq!(device.text(leaf), after);
}

#[test]
fn a_closing_view_can_still_save_after_the_notebook_restarted() {
    let mut device = Device::new();
    let mut last = device.edit("v", DAY, &whole("", "local"));
    device.restart();
    device.send(&json!({"type": "add", "day": TODAY, "text": "remote"}));
    let now = device.send(&last).swap_remove(0);
    device.send(&json!({"type": "close", "view": "v"}));
    last["epoch"] = now["epoch"].clone();
    last["base"] = now["rev"].clone();
    last["restore"] = whole(now["body"]["text"].as_str().unwrap(), "");
    for _ in 0..2 {
        assert_eq!(device.send(&last)[0]["type"], "saved");
    }
    let later = device.edit("v", DAY, &whole("remote", "late"));
    assert_eq!(device.send(&later)[0]["type"], "saved");
    device.restart();
    assert_eq!(device.text(DAY), "late\nlocal");
}

#[test]
fn an_edit_that_starts_from_what_the_view_had_keeps_the_order_of_ink_and_the_others_text() {
    let mut device = Device::new();
    let leaf = "page:ideas";
    let dot = |id: u64, at| json!({"id": id, "width": 1, "points": [at, at, 0]});
    device.put(
        leaf,
        serde_json::from_value(json!({
            "text": "remote\nfirst\n![](ink:s)", "ink": {"s": {"height": 240, "strokes": [dot(1, 0), dot(2, 1)]}}
        }))
        .unwrap(),
    );
    let mut edit = device.edit(
        "v",
        leaf,
        &json!({
            "text": {"at": 5, "remove": 0, "insert": "!"},
            "ink": {"s": {"height": 240, "remove": [1], "insert": [[0, dot(9_007_199_254_740_991, 4)]]}}
        }),
    );
    edit["restore"] = json!({"text": {"at": 0, "remove": 7, "insert": ""}});
    device.send(&edit);
    let body = device.body(leaf);
    assert_eq!(body.text, "remote\nfirst!\n![](ink:s)");
    let ids: Vec<_> = body.ink["s"].strokes.iter().map(|s| s.id.0).collect();
    assert_eq!(ids, [9_007_199_254_740_991, 2]);
}

#[test]
fn a_page_that_is_too_long_takes_only_what_makes_it_shorter() {
    let mut device = Device::new();
    device.write(DAY, "short");
    assert_eq!(device.write(DAY, &lines(1, 4000))["full"], true);
    assert_eq!(device.text(DAY), "short");

    // Two devices that both wrote much while apart made one page of it.
    let long = format!("{}\n{}", lines(2, 700), lines(3, 700));
    let body = Body {
        text: long.clone(),
        ..Body::default()
    };
    let days = BTreeMap::from([(TODAY.to_owned(), body)]);
    device.restart();
    let bytes = Unit::Week { days }.encode();
    assert!(bytes.len() > MOST_UNIT_BYTES);
    let mut device = Device::new();
    device.notes.fetched("week:2026-11-23", 1, &bytes).unwrap();
    // One letter less can make the packed copy longer.
    let mut shorter = long;
    shorter.remove(10);
    assert_eq!(device.write(DAY, &shorter)["type"], "saved");
    assert_eq!(device.write(DAY, &format!("{shorter}\nmore"))["full"], true);
    assert_eq!(device.text(DAY), shorter);
}

#[test]
fn a_large_sketch_has_room_beside_the_text_but_not_without_end() {
    let mut device = Device::new();
    let leaf = "page:diagram";
    let text = lines(4, 400);
    device.write(leaf, &text);
    let mut numbers = noise(5).map(|n| f64::from(n % 9999) / 10.0);
    let mut sketch = |count: usize| -> Vec<Value> {
        let mut path = || {
            let points: Vec<_> = numbers.by_ref().take(50).map(|n| n.to_string()).collect();
            json!({"d": format!("M{}", points.join(" ")), "rgb": 0x28_2523, "tenths": 15})
        };
        (0..count).map(|_| path()).collect()
    };
    let mut change = |device: &Device, id: &str, count| {
        let at = device.text(leaf).encode_utf16().count();
        json!({
            "text": {"at": at, "remove": 0, "insert": format!("\n![](ink:{id})")},
            "ink": {id: {"height": 640, "sketch": sketch(count)}}
        })
    };
    let first = change(&device, "s1", 480);
    let edit = device.edit("v", leaf, &first);
    assert_eq!(device.send(&edit)[0]["type"], "saved");
    let packed = device.notes.units[leaf].local.for_sync().unwrap().unwrap();
    assert!((MOST_UNIT_BYTES..1024 * 1024).contains(&packed.len()));

    let grown = device.edit("v", leaf, &whole("", &lines(6, 1500)));
    assert_eq!(device.send(&grown)[0]["full"], true);
    let refused = (1..9).find(|there| {
        let one_more = change(&device, &format!("s{}", there + 1), 480);
        let edit = device.edit("v", leaf, &one_more);
        device.send(&edit)[0]["type"] == "refused"
    });
    assert_eq!(Some(device.body(leaf).ink.len()), refused);
}

/// An edit cut into pieces of that many bytes.
fn pieces(edit: &Value, size: usize) -> Vec<Value> {
    let json = edit.to_string();
    let parts: Vec<_> = json.as_bytes().chunks(size).collect();
    let piece = |(index, part): (usize, &&[u8])| {
        json!({
            "type": "editPart", "view": edit["view"], "leaf": edit["leaf"], "seq": edit["seq"], "epoch": edit["epoch"],
            "index": index, "total": parts.len(), "part": std::str::from_utf8(part).unwrap()
        })
    };
    parts.iter().enumerate().map(piece).collect()
}

#[test]
fn a_long_edit_counts_once_or_not_at_all() {
    let mut device = Device::new();
    let leaf = "page:ideas";
    let send = |device: &mut Device, pieces: &[Value]| -> Vec<Value> {
        pieces.iter().flat_map(|piece| device.send(piece)).collect()
    };
    let edit = device.edit("v", leaf, &whole("", "first line\nsecond line"));
    let parts = pieces(&edit, 32);
    for missing in 0..parts.len() - 1 {
        let mut some = parts.clone();
        some.remove(missing);
        let answers = send(&mut device, &some);
        assert_eq!(answers.len(), 1, "without piece {missing}");
        assert_eq!(
            (&answers[0]["type"], &answers[0]["full"]),
            (&json!("refused"), &json!(false))
        );
        assert_eq!(device.text(leaf), "");
    }
    // A view that starts again cuts it as it likes. What it sent before counts for nothing.
    send(&mut device, &parts[..parts.len() / 2]);
    assert_eq!(send(&mut device, &pieces(&edit, 45))[0]["type"], "saved");
    let rev = device.notes.past.rev(leaf);
    assert_eq!(send(&mut device, &parts)[0]["type"], "saved");
    assert_eq!(device.notes.past.rev(leaf), rev);

    // The pieces can only be an edit, and the one that they say.
    let close =
        json!({"type": "close", "view": "v", "leaf": leaf, "seq": 2, "epoch": device.notes.epoch});
    assert_eq!(send(&mut device, &pieces(&close, 40))[0]["type"], "refused");
    let long = device.edit(
        "v",
        leaf,
        &whole("first line\nsecond line", &lines(7, 6000)),
    );
    let answers = send(&mut device, &pieces(&long, 180 * 1024));
    assert_eq!((answers.len(), &answers[0]["full"]), (1, &json!(true)));
    assert_eq!(device.text(leaf), "first line\nsecond line");
}

#[test]
fn a_large_page_that_two_sides_changed_merges_in_pieces_both_ways() {
    let mut device = Device::new();
    let leaf = "page:ideas";
    let long = |title: &str, letter: &str| format!("{title}\n{}", letter.repeat(2_359_296));
    let (mine, theirs) = (long("Title", "a"), long("RemoteTitle", "b"));
    device.put(
        leaf,
        Body {
            text: theirs.clone(),
            ..Body::default()
        },
    );
    let mut edit = device.edit(
        "v",
        leaf,
        &json!({"text": {"at": 0, "remove": 0, "insert": "!"}}),
    );
    edit["restore"] = whole(&theirs, &mine);
    let mut frames = Vec::new();
    for piece in pieces(&edit, 200 * 1024) {
        assert!(piece.to_string().len() <= MOST_FRAME_BYTES);
        frames.extend(device.send(&piece));
    }
    let answer: Value = serde_json::from_str(&joined(&frames)).unwrap();
    assert_eq!(answer["body"]["text"], long("RemoteTitle\n!Title", "b"));
}

/// Puts a reply together from the pieces that a view gets.
pub(super) fn joined(frames: &[Value]) -> String {
    let mut whole = String::new();
    for (index, frame) in frames.iter().enumerate() {
        assert_eq!(
            (&frame["type"], &frame["id"]),
            (&json!("part"), &frames[0]["id"])
        );
        assert_eq!(
            (&frame["index"], &frame["total"]),
            (&json!(index), &json!(frames.len()))
        );
        let part = frame["part"].as_str().unwrap();
        assert!(part.len() <= MOST_VIEW_PART_BYTES);
        whole += part;
    }
    whole
}

#[test]
fn a_removal_that_failed_and_comes_again_after_a_restart_leaves_the_note_intact() {
    let mut device = Device::new();
    device.list("v", 1, &["ideas"]);
    device.write("page:ideas", "words");
    let base = device.notes.past.rev(PAGES);
    let remove = json!({
        "type": "pages", "view": "v", "epoch": device.notes.epoch, "base": base, "pages": [], "categories": []
    });
    let blocked = device.folder.path().join("pages.new");
    std::fs::create_dir(&blocked).unwrap();
    assert!(device.notes.frame(&remove.to_string()).is_err());
    std::fs::remove_dir(blocked).unwrap();
    device.restart();
    assert!(device.send(&remove).is_empty());
    assert_eq!(device.listed(), ["ideas"]);
    assert_eq!(device.text("page:ideas"), "words");
}
