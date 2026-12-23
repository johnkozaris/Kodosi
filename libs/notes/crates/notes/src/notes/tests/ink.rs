use super::*;
use crate::{
    chunks::Part,
    ink::{Color, Paper, Tool},
};

#[test]
fn a_long_handwritten_page_saves_offline_and_only_new_ink_travels_when_it_grows() {
    let mut device = Device::new();
    let leaf = "page:writing";
    device.notes.full(true);
    for batch in 0..10 {
        let added = handwriting(batch * 180, 180);
        let insert: Vec<_> = (batch as usize * 180..).zip(&added).collect();
        let change = json!({"ink": {"page:": {"height": 1000, "insert": insert}}});
        let edit = device.edit("v", leaf, &change);
        assert!(device.send(&edit)[0].get("body").is_none());
    }
    device.restart();
    let original = device.body(leaf);
    assert_eq!(original.ink[PAPER].strokes, handwriting(0, 1800));
    let mut uploads = Vec::new();
    while let Some(push) = device.notes.push().unwrap() {
        assert!(push.bytes.len() <= 512 * 1024);
        device.notes.pushed(1).unwrap();
        uploads.push(push);
    }
    let page = uploads.pop().unwrap();
    assert!(page.unit == leaf && uploads.len() >= 2);

    // Nobody sees the page before all of its ink is there, also not after a restart.
    let mut peer = Device::new();
    peer.notes.fetched(leaf, 1, &page.bytes).unwrap();
    let read = json!({"type": "getLeaf", "leaf": leaf});
    assert!(peer.body(leaf).is_blank() && peer.send(&read).is_empty());
    peer.restart();
    for push in &uploads {
        peer.notes.fetched(&push.unit, 1, &push.bytes).unwrap();
    }
    assert_eq!(peer.body(leaf), original);
    assert!(!peer.send(&read).is_empty());

    let mut longer = original;
    let strokes = &mut longer.ink.get_mut(PAPER).unwrap().strokes;
    strokes.extend(handwriting(1800, 1));
    device.put(leaf, longer.clone());
    let mut bytes = 0;
    while let Some(push) = device.notes.push().unwrap() {
        bytes += push.bytes.len();
        assert!(uploads.iter().all(|sent| sent.unit != push.unit));
        let version = push.expected + 1;
        peer.notes
            .fetched(&push.unit, version, &push.bytes)
            .unwrap();
        device.notes.pushed(version).unwrap();
    }
    assert!(bytes < 128 * 1024);
    assert_eq!(peer.body(leaf), longer);
}

#[test]
fn a_week_of_writing_does_not_grow_past_what_a_device_can_send() {
    let mut device = Device::new();
    for day in 14..=20 {
        device.put(
            &format!("day:2026-12-{day}"),
            written("", handwriting(day * 1000, 190)),
        );
    }
    let week = &device.notes.units["week:2026-12-14"].local;
    assert!(serde_json::to_vec(week).unwrap().len() < 192 * 1024);
    device.restart();
    for day in 14..=20 {
        let body = device.body(&format!("day:2026-12-{day}"));
        assert_eq!(body.ink[PAPER].strokes, handwriting(day * 1000, 190));
    }
}

#[test]
fn simultaneous_edits_to_archived_ink_keep_erasures_rows_and_both_new_strokes() {
    let (mut a, mut b, mut server) = (Device::new(), Device::new(), Server::default());
    let mut start = written("Plan\nRoof", handwriting(1, 1200));
    start.ink.get_mut(PAPER).unwrap().paper = Some(Paper::Ruled);
    a.put(DAY, start.clone());
    server.trade(&mut a, &mut b);
    let drawn = |erased: usize, first| {
        let mut body = start.clone();
        let strokes = &mut body.ink.get_mut(PAPER).unwrap().strokes;
        strokes.remove(erased);
        strokes.extend(handwriting(first, 1));
        body
    };
    let mut left = drawn(10, 4000);
    left.replace_text("Before\nPlan\nRoof".into());
    a.put(DAY, left);
    b.put(DAY, drawn(501, 5000));
    server.trade(&mut a, &mut b);
    server.trade(&mut b, &mut a);
    let merged = a.body(DAY);
    assert_eq!(b.body(DAY), merged);
    let strokes = &merged.ink[PAPER].strokes;
    assert_eq!(strokes.len(), 1200);
    assert!(
        strokes
            .iter()
            .all(|s| s.row == Some(2) && !matches!(s.id.0, 11 | 502))
    );
    assert!(
        [4000, 5000]
            .iter()
            .all(|id| strokes.iter().any(|s| s.id.0 == *id))
    );
    a.restart();
    assert_eq!(a.body(DAY), merged);
}

#[test]
fn a_very_long_stroke_opens_as_one_mark_in_replies_that_a_view_can_take() {
    let mut device = Device::new();
    let mut stroke = handwriting(1, 1).pop().unwrap();
    stroke.points = [i32::MIN, i32::MAX, 255].repeat(250_000).into();
    stroke.tool = Some(Tool::Marker);
    stroke.color = Some(Color::Purple);
    let body = written(&"🖊".repeat(530_000), vec![stroke]);
    device.put(DAY, body.clone());
    device.restart();
    // It is too much for the opening, which says so, and comes when somebody turns to it.
    let book = device.open("v", TODAY);
    assert!(book.get("week").is_none() && book["leaves"] == json!([]));
    assert_eq!(book["days"][0]["hasInk"], true);
    let week = device.send(&json!({"type": "week", "view": "v", "monday": "2026-11-23"}));
    assert_eq!(
        (&week[0]["leaves"], &week[0]["deferred"]),
        (&json!([]), &json!([DAY]))
    );
    let reply = device.send(&json!({"type": "getLeaf", "leaf": DAY}));
    assert!(reply.len() > 8);
    let leaf: Value = serde_json::from_str(&edits::joined(&reply)).unwrap();
    assert!(serde_json::from_value::<Body>(leaf["body"].clone()).unwrap() == body);
}

#[test]
fn erasing_a_page_keeps_its_blocks_until_the_last_unanswered_write_is_settled() {
    let mut device = Device::new();
    let leaf = "page:paper";
    let original = written("", handwriting(1, 300));
    device.put(leaf, original.clone());
    let block = device.notes.push().unwrap().unwrap();
    assert!(block.unit.starts_with("ink:"));
    device.notes.pushed(1).unwrap();
    let page = device.notes.push().unwrap().unwrap();
    assert_eq!(page.unit, leaf);
    device.notes.dropped(true).unwrap();
    device.put(leaf, Body::default());
    device.restart();
    device.notes.fetched(leaf, 1, &page.bytes).unwrap();
    assert!(device.body(leaf).is_blank());
    assert!(!device.notes.units[&block.unit].local.is_blank());
    assert_eq!(device.notes.push().unwrap().unwrap().unit, leaf);
    device.notes.pushed(2).unwrap();
    let removal = device.notes.push().unwrap().unwrap();
    assert_eq!(removal.unit, block.unit);
    assert!(Unit::decode(&removal.bytes).unwrap().is_blank());
    device.notes.pushed(2).unwrap();

    device.put(leaf, original.clone());
    device.restart();
    assert_eq!(device.body(leaf), original);
    let again = device.notes.push().unwrap().unwrap();
    assert!(again.unit.starts_with("ink:") && again.unit != block.unit);
}

#[test]
fn a_notebook_that_waits_for_ink_joins_another_with_what_it_has() {
    let root = tempfile::tempdir().unwrap();
    let folders = ["local", "deleted"].map(|name| root.path().join(name));
    let (page, week) = ("page:plan", "week:2026-11-23");
    let own = written("Keep this page", handwriting(1, 320));
    {
        let mut source = Notes::open(&folders[1]).unwrap();
        source.put(page, own.clone(), None).unwrap();
        let day = Body {
            text: "[ ] Keep this week".to_owned(),
            ..Body::default()
        };
        source.put(DAY, day, None).unwrap();
        // The others wrote on, and one of their blocks has not come yet.
        let mut far = written("From far away", Vec::new());
        far.ink.get_mut(PAPER).unwrap().parts = vec![Part::Run {
            block: "ink:0123456789abcdef0123456789abcdef".to_owned(),
            first: 0,
            count: 1,
            row: None,
        }];
        let days = BTreeMap::from([(TODAY.to_owned(), far.clone())]);
        for (name, unit) in [
            (page, Unit::Page { body: far }),
            (week, Unit::Week { days }),
        ] {
            source.fetched(name, 5, &unit.encode()).unwrap();
            assert!(source.units[name].waiting.is_some());
        }
    }
    Notes::take_in(&folders[0], &folders[1]).unwrap();
    assert!(!folders[1].exists());
    let target = Notes::open(&folders[0]).unwrap();
    assert_eq!(target.body(page).unwrap(), own);
    assert_eq!(target.body(DAY).unwrap().text, "[ ] Keep this week");
}
