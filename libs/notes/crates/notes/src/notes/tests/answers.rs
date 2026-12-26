use super::*;
use crate::book::File;

const LEAF: &str = "page:one";
const SKETCH: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="260" viewBox="0 0 1000 260" fill="none" stroke-linecap="round" stroke-linejoin="round">
<path d="M10 10L20 20" stroke="#282523" stroke-width="1.5"/>
</svg>"##;

fn file(name: &str, mime: &str, bytes: &str) -> Option<File> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    Some(File {
        name: name.into(),
        mime: mime.into(),
        size: bytes.len() as u64,
        data: STANDARD.encode(bytes),
    })
}

impl Device {
    /// Dosi answers a question from this page. Gives what became of that, and what the view hears.
    fn answered(&mut self, leaf: &str, words: &str, shown: Option<File>) -> (Landed, Vec<Value>) {
        let reply = Reply {
            leaf: leaf.into(),
            name: "Dosi".into(),
            words: words.into(),
            shown,
        };
        let (landed, answer) = self.notes.answer(reply).unwrap();
        assert_eq!(answer.changed, landed == Landed::OnPage);
        (landed, said(&answer.frames))
    }

    fn take_off(&mut self, leaf: &str, rev: &Value) -> Vec<Value> {
        self.send(&json!({"type": "takeOff", "leaf": leaf, "rev": rev}))
    }
}

/// A note with handwriting that hangs below its last line.
fn note() -> (Device, Body) {
    let mut device = Device::new();
    device.list("v", 1, &["one"]);
    let mut page = written("Sync\n\n", handwriting(1, 3));
    for (row, stroke) in page
        .ink
        .get_mut(PAPER)
        .unwrap()
        .strokes
        .iter_mut()
        .enumerate()
    {
        stroke.row = Some(row as u32);
    }
    device.put(LEAF, page.clone());
    (device, page)
}

#[test]
fn an_answer_stands_below_the_ink_on_every_device_and_moves_nothing() {
    let (mut device, page) = note();
    let words =
        "# One queue each\n\nThe **device** owns a retry.\n- push\n  - pull\n\n```sh\n# go\n\ngo";
    let (landed, heard) = device.answered(LEAF, words, None);
    let below = "> **One queue each**\n> \n> The **device** owns a retry.\n> \u{2022} push\n>   \u{2022} pull\n```sh\n# go\n\ngo\n```\n";
    let after = device.body(LEAF);
    assert_eq!(after.text, format!("Sync\n\n\n![](space:)\n{below}"));
    assert_eq!((landed, &after.ink), (Landed::OnPage, &page.ink));
    assert_eq!(heard[0]["body"]["text"], after.text);
    assert_eq!(
        heard[1],
        json!({"type": "answered", "leaf": LEAF, "rev": heard[0]["rev"], "name": "Dosi"})
    );

    let mut phone = Device::new();
    Server::default().trade(&mut device, &mut phone);
    assert_eq!(phone.body(LEAF), after);

    let (_, heard) = device.answered(DAY, "A whale.", None);
    assert_eq!(heard[0]["body"]["text"], "> A whale.\n");
    assert_eq!(heard[1]["days"][0]["title"], "A whale.");
}

#[test]
fn undo_takes_an_answer_off_and_nothing_that_was_written_since() {
    for (shown, line) in [
        (file("whale.ink.svg", "image/svg+xml", SKETCH), "![](ink:"),
        (file("whale.jpg", "image/jpeg", "a"), "![](file:"),
    ] {
        let (mut device, page) = note();
        let (_, heard) = device.answered(LEAF, "A whale.", shown);
        let text = device.text(LEAF);
        assert!(text.contains(line), "{text}");
        let after = device.body(LEAF);
        assert_eq!(after.ink.len() + after.files.len(), 2);

        device.write(
            LEAF,
            &format!("Sync it\n{}And why?", text.trim_start_matches("Sync\n")),
        );
        assert!(device.take_off(LEAF, &json!(1)).is_empty(), "another one");
        let heard = device.take_off(LEAF, &heard[0]["rev"]);
        let left = device.body(LEAF);
        assert_eq!(heard[0]["body"], serde_json::to_value(&left).unwrap());
        assert_eq!(left.text, "Sync it\n\n\nAnd why?");
        assert_eq!((&left.ink, left.files.len()), (&page.ink, 0));
        let files = device
            .notes
            .units
            .keys()
            .filter(|name| name.starts_with("file:"));
        assert_eq!(files.count(), 0);
        assert!(device.take_off(LEAF, &heard[0]["rev"]).is_empty());
    }
}

#[test]
fn a_page_that_cannot_have_an_answer_stays_as_it_is() {
    let (mut device, page) = note();
    let long = noise(7)
        .take(9000)
        .map(|n| format!("{n:x} "))
        .collect::<String>();
    for (leaf, words, landed) in [
        ("page:gone", "A whale.", Landed::Nowhere),
        (LEAF, &long, Landed::Full),
        (LEAF, "", Landed::Full),
    ] {
        let shown = file(
            "whale.jpg",
            "image/jpeg",
            if words.is_empty() { "" } else { "a" },
        );
        assert_eq!(device.answered(leaf, words, shown), (landed, Vec::new()));
        assert_eq!(device.body(LEAF), page);
        let files = device
            .notes
            .units
            .keys()
            .filter(|name| name.starts_with("file:"));
        assert_eq!(files.count(), 0);
    }
}
