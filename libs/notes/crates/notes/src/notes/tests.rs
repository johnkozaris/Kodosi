use std::collections::BTreeMap;

use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::{
    body::Body,
    ink::{Ink, PAGE as PAPER, Stroke},
};

mod answers;
mod days;
mod edits;
mod files;
mod ink;
mod sync;

const TODAY: &str = "2026-11-28";
const DAY: &str = "day:2026-11-28";

/// A notebook on a device of its own, with a view that is called "v".
struct Device {
    folder: TempDir,
    notes: Notes,
}

impl Device {
    fn new() -> Self {
        Self::on(TODAY)
    }

    fn on(today: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let notes = Notes::open(folder.path()).unwrap();
        let mut device = Self { folder, notes };
        device.open("v", today);
        device
    }

    fn restart(&mut self) {
        self.notes = Notes::open(self.folder.path()).unwrap();
        self.open("v", TODAY);
    }

    fn open(&mut self, view: &str, today: &str) -> Value {
        let said = self.send(&json!({"type": "open", "view": view, "today": today}));
        said.into_iter().next().unwrap()
    }

    fn send(&mut self, message: &Value) -> Vec<Value> {
        said(&self.notes.frame(&message.to_string()).unwrap().frames)
    }

    /// An edit of the page as it is now, with the next number of the view.
    fn edit(&self, view: &str, leaf: &str, change: &Value) -> Value {
        json!({
            "type": "edit", "view": view, "leaf": leaf, "seq": self.notes.seen(view, leaf).unwrap() + 1,
            "epoch": self.notes.epoch, "base": self.notes.past.rev(leaf), "change": change
        })
    }

    /// Puts other words on the page, and answers with what the view heard first.
    fn write(&mut self, leaf: &str, text: &str) -> Value {
        let edit = self.edit("v", leaf, &whole(&self.text(leaf), text));
        self.send(&edit).swap_remove(0)
    }

    fn list(&mut self, view: &str, base: u32, ids: &[&str]) -> Vec<Value> {
        let pages: Vec<_> = ids
            .iter()
            .map(|id| json!({"id": id, "name": id, "kind": "notes"}))
            .collect();
        let epoch = &self.notes.epoch;
        self.send(&json!({
            "type": "pages", "view": view, "epoch": epoch, "base": base, "pages": pages, "categories": []
        }))
    }

    fn listed(&self) -> Vec<&str> {
        let pages = self.notes.list().pages.iter();
        pages.map(|page| page.id.as_str()).collect()
    }

    fn put(&mut self, leaf: &str, body: Body) {
        assert!(self.notes.put(leaf, body, None).unwrap());
    }

    fn body(&self, leaf: &str) -> Body {
        self.notes.body(leaf).unwrap()
    }

    fn text(&self, leaf: &str) -> String {
        self.body(leaf).text
    }
}

fn said(frames: &[String]) -> Vec<Value> {
    frames
        .iter()
        .map(|frame| serde_json::from_str(frame).unwrap())
        .collect()
}

/// The change from one text to another in one piece.
fn whole(from: &str, to: &str) -> Value {
    json!({"text": {"at": 0, "remove": from.encode_utf16().count(), "insert": to}})
}

/// The backend, which takes a unit only from somebody who knows the newest one.
#[derive(Default)]
struct Server(BTreeMap<String, (u64, Vec<u8>)>);

impl Server {
    fn trade(&mut self, from: &mut Device, to: &mut Device) {
        while let Some(push) = from.notes.push().unwrap() {
            let newest = self.0.get(&push.unit).map_or(0, |(version, _)| *version);
            if newest == push.expected {
                self.0.insert(push.unit, (newest + 1, push.bytes));
                from.notes.pushed(newest + 1).unwrap();
            } else {
                let (version, bytes) = &self.0[&push.unit];
                from.notes.fetched(&push.unit, *version, bytes).unwrap();
            }
        }
        for (unit, (version, bytes)) in &self.0 {
            to.notes.fetched(unit, *version, bytes).unwrap();
        }
    }
}

fn noise(seed: u32) -> impl Iterator<Item = u32> {
    std::iter::successors(Some(seed), |seed| {
        let mut next = *seed;
        next ^= next << 13;
        next ^= next >> 17;
        next ^= next << 5;
        Some(next)
    })
    .skip(1)
}

/// Lines that no packer makes shorter.
fn lines(seed: u32, count: usize) -> String {
    let letters: Vec<_> = noise(seed)
        .map(|n| char::from(b'a' + (n % 26) as u8))
        .take(count * 50)
        .collect();
    let lines = letters
        .chunks(50)
        .map(|line| line.iter().collect::<String>());
    lines.collect::<Vec<_>>().join("\n")
}

fn handwriting(first: u64, count: u64) -> Vec<Stroke> {
    let stroke = |id: u64| {
        let mut points = vec![3500, id as i32 * 80, 100];
        for n in noise(0x9e37_79b9_u32.wrapping_mul(id as u32 + 1)).take(60) {
            points.extend([
                (n & 255) as i32 - 50,
                ((n >> 8) & 511) as i32 - 256,
                ((n >> 17) & 127) as i32,
            ]);
        }
        serde_json::from_value(
            json!({"id": id, "width": 4, "points": points, "subunits": 64, "row": 1}),
        )
    };
    (first..first + count)
        .map(|id| stroke(id).unwrap())
        .collect()
}

/// A page with pen strokes on its paper.
fn written(text: &str, strokes: Vec<Stroke>) -> Body {
    let ink = Ink {
        height: 1000,
        strokes,
        ..Ink::default()
    };
    Body {
        text: text.to_owned(),
        ink: BTreeMap::from([(PAPER.to_owned(), ink)]),
        ..Body::default()
    }
}
