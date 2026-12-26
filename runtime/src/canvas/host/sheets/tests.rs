use std::{collections::HashMap, time::Duration};

use notes::{FromSheet, Mark, Place, Sheet, Shows, Still, Stroke, StrokeId, ToSheet};
use serde_json::{Value, json};

use super::super::tests::canvas;
use crate::{
    canvas::{CanvasHandle, CanvasMarks, CanvasRequest},
    files::SentFile,
    pipe::{PipeEnds, SHEET_PIPE},
};

/// A canvas that shows these pictures, and their keys.
async fn shows(folder: &std::path::Path, names: &[&str]) -> (CanvasHandle, Vec<String>) {
    let canvas = canvas(folder);
    canvas.moved_to(folder.to_owned());
    let mut keys = Vec::new();
    for name in names {
        let picture = crate::files::picture_fixtures::SCREENSHOT.into();
        let file = SentFile::new(picture, (*name).to_owned()).unwrap();
        keys.push(canvas.attach(file, false).await.unwrap());
    }
    (canvas, keys)
}

struct Device(PipeEnds);

impl Device {
    async fn of(person: &str, canvas: &CanvasHandle, key: &str) -> Self {
        let [view, id, name] = [(); 3].map(|()| person.to_owned());
        let key = format!("{SHEET_PIPE}{key}");
        Self(canvas.document(&key, view, id, name, None).await.unwrap())
    }

    /// It has so many pictures of this sheet.
    async fn looks(&mut self, sheet: Option<&str>, stills: usize) -> FromSheet {
        let sheet = sheet.map(str::to_owned);
        self.says(ToSheet::Look { sheet, stills }).await;
        self.hears().await
    }

    async fn says(&self, said: ToSheet) {
        let frame = serde_json::to_vec(&said).unwrap();
        self.0.sender.send(frame).await.unwrap();
    }

    async fn hears(&mut self) -> FromSheet {
        let frame = tokio::time::timeout(Duration::from_secs(5), self.0.receiver.recv());
        serde_json::from_slice(&frame.await.unwrap().unwrap()).unwrap()
    }
}

fn stroke(id: u64) -> Stroke {
    serde_json::from_value(json!({ "id": id, "width": 4, "points": [0, 0, 128] })).unwrap()
}

fn ids(ids: &[u64]) -> Vec<StrokeId> {
    ids.iter().map(|id| stroke(*id).id).collect()
}

fn marks(marks: &[(u64, Option<&str>)]) -> Vec<Mark> {
    let mark = |(id, by): &(u64, Option<&str>)| Mark {
        stroke: stroke(*id),
        by: by.map(str::to_owned),
    };
    marks.iter().map(mark).collect()
}

fn place() -> Place {
    Place {
        shows: Shows::Revision(1),
        width: 800.0,
        height: 600.0,
        whole: 1800.0,
    }
}

fn still(sheet: &str, index: usize) -> Still {
    Still {
        sheet: sheet.to_owned(),
        index,
        mime: "image/png".to_owned(),
        data: "AAAA".to_owned(),
        top: 600.0 * index as f64,
        over: Vec::new(),
    }
}

fn begin(sheet: &str, add: &[u64]) -> ToSheet {
    ToSheet::Begin {
        place: place(),
        still: still(sheet, 0),
        add: add.iter().map(|id| stroke(*id)).collect(),
    }
}

fn change(sheet: &str, add: &[u64], drop: &[u64]) -> ToSheet {
    ToSheet::Change {
        sheet: sheet.to_owned(),
        add: add.iter().map(|id| stroke(*id)).collect(),
        drop: ids(drop),
    }
}

fn all(sheet: &str, stills: usize, strokes: &[(u64, Option<&str>)]) -> FromSheet {
    FromSheet::Sheet {
        sheet: Some(Sheet {
            id: sheet.to_owned(),
            place: place(),
            stills,
            marks: marks(strokes),
        }),
    }
}

fn changed(sheet: &str, add: &[(u64, Option<&str>)], drop: &[u64]) -> FromSheet {
    FromSheet::Changed {
        sheet: sheet.to_owned(),
        add: marks(add),
        drop: ids(drop),
    }
}

const NOTHING: FromSheet = FromSheet::Sheet { sheet: None };

/// The page of the marks plays the same conversation in its own test, so both sides keep the same rules.
const TWO_DEVICES: &str =
    include_str!("../../../../../libs/notes/views/kit/src/markup/two-devices.jsonl");

#[tokio::test]
async fn the_sheet_says_to_two_devices_what_their_page_expects() {
    let folder = tempfile::tempdir().unwrap();
    let (canvas, keys) = shows(folder.path(), &["plan.png"]).await;
    let mut devices = HashMap::new();
    for line in TWO_DEVICES.lines().filter(|line| line.starts_with('[')) {
        let step: Vec<Value> = serde_json::from_str(line).unwrap();
        let [who, how] = [&step[0], &step[1]].map(|word| word.as_str().unwrap());
        match how {
            "opens" => {
                let device = Device::of(who, &canvas, &keys[0]).await;
                devices.insert(who.to_owned(), device);
            }
            "leaves" => drop(devices.remove(who)),
            "says" => {
                let said = serde_json::from_value(step[2].clone()).unwrap();
                devices[who].says(said).await;
            }
            "hears" => {
                let expected: FromSheet = serde_json::from_value(step[2].clone()).unwrap();
                let heard = devices.get_mut(who).unwrap().hears().await;
                assert_eq!(heard, expected, "{line}");
            }
            _ => {}
        }
    }
}

#[tokio::test]
async fn people_draw_on_the_sheet_of_whoever_was_first_and_it_ends_with_its_last_stroke() {
    let folder = tempfile::tempdir().unwrap();
    let (canvas, keys) = shows(folder.path(), &["plan.png"]).await;
    let mut ana = Device::of("Ana", &canvas, &keys[0]).await;
    let mut ben = Device::of("Ben", &canvas, &keys[0]).await;
    assert_eq!(ana.looks(None, 0).await, NOTHING);
    assert_eq!(ben.looks(None, 0).await, NOTHING);

    ana.says(begin("first", &[1])).await;
    assert_eq!(ana.hears().await, all("first", 1, &[(1, None)]));
    assert_eq!(ben.hears().await, all("first", 1, &[(1, Some("Ana"))]));
    assert_eq!(ben.hears().await, FromSheet::Still(still("first", 0)));

    ben.says(begin("second", &[2])).await;
    ben.says(change("second", &[2], &[])).await;
    ben.says(change("first", &[3], &[])).await;
    assert_eq!(ben.hears().await, changed("first", &[(3, None)], &[]));
    assert_eq!(
        ana.hears().await,
        changed("first", &[(3, Some("Ben"))], &[])
    );
    ana.says(ToSheet::Still(still("first", 1))).await;
    assert_eq!(ben.hears().await, FromSheet::Still(still("first", 1)));

    ana.says(change("first", &[], &[1, 3])).await;
    assert_eq!(ana.hears().await, NOTHING);
    assert_eq!(ben.hears().await, NOTHING);
    let mut state = canvas.state();
    state
        .wait_for(|canvas| canvas.marks.is_empty())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_device_that_comes_back_says_its_strokes_again_and_brings_none_back_that_was_taken_off() {
    let folder = tempfile::tempdir().unwrap();
    let (canvas, keys) = shows(folder.path(), &["plan.png"]).await;
    let mut ana = Device::of("Ana", &canvas, &keys[0]).await;
    ana.says(begin("sheet", &[1, 2])).await;
    ana.hears().await;
    drop(ana);

    let mut ben = Device::of("Ben", &canvas, &keys[0]).await;
    ben.looks(None, 0).await;
    assert_eq!(ben.hears().await, FromSheet::Still(still("sheet", 0)));
    ben.says(change("sheet", &[], &[2])).await;
    assert_eq!(ben.hears().await, changed("sheet", &[], &[2]));

    let mut ana = Device::of("Ana", &canvas, &keys[0]).await;
    let there = ana.looks(Some("sheet"), 1).await;
    assert_eq!(there, all("sheet", 1, &[(1, None)]));
    ana.says(change("sheet", &[1, 2, 3], &[])).await;
    let again = ana.hears().await;
    assert_eq!(again, changed("sheet", &[(1, None), (3, None)], &[2]));
    let again = changed("sheet", &[(1, Some("Ana")), (3, Some("Ana"))], &[2]);
    assert_eq!(ben.hears().await, again);

    drop(ana);
    ben.says(change("sheet", &[], &[1, 3])).await;
    assert_eq!(ben.hears().await, NOTHING);
    let mut ana = Device::of("Ana", &canvas, &keys[0]).await;
    assert_eq!(ana.looks(Some("sheet"), 1).await, NOTHING);
    ana.says(change("sheet", &[4], &[])).await;
    ana.says(begin("next", &[4])).await;
    assert_eq!(ana.hears().await, all("next", 1, &[(4, None)]));
}

#[tokio::test]
async fn an_agent_takes_only_the_strokes_that_it_got_and_a_file_takes_only_its_own_sheet_along() {
    let folder = tempfile::tempdir().unwrap();
    let (canvas, keys) = shows(folder.path(), &["plan.png", "map.png"]).await;
    let [plan, map] = &keys[..] else {
        panic!("two")
    };
    let mut ana = Device::of("Ana", &canvas, plan).await;
    let mut ben = Device::of("Ben", &canvas, map).await;
    ana.says(begin("plan", &[1, 2])).await;
    ben.says(begin("map", &[3])).await;
    ana.hears().await;
    ben.hears().await;

    let erase = CanvasRequest::Erase {
        key: plan.clone(),
        sheet: "plan".to_owned(),
        strokes: ids(&[1, 3]),
    };
    canvas.request(erase).await.unwrap();
    assert_eq!(ana.hears().await, changed("plan", &[], &[1, 3]));

    let keys = vec![map.clone()];
    canvas
        .request(CanvasRequest::Remove { keys })
        .await
        .unwrap();
    assert!(ben.0.receiver.recv().await.is_none(), "its file left");
    assert_eq!(ana.looks(None, 0).await, all("plan", 1, &[(2, None)]));
}

#[tokio::test]
async fn marks_are_news_again_when_somebody_draws_after_nobody_was_there() {
    let folder = tempfile::tempdir().unwrap();
    let (canvas, keys) = shows(folder.path(), &["plan.png"]).await;
    let mut state = canvas.state();
    let mut ana = Device::of("Ana", &canvas, &keys[0]).await;
    ana.says(begin("sheet", &[1])).await;
    ana.hears().await;
    ana.says(change("sheet", &[2], &[])).await;
    ana.hears().await;
    let first = state.borrow().marks[0].clone();
    assert!(first.key == keys[0] && first.open);

    drop(ana);
    let left = |marks: &CanvasMarks| {
        *marks
            == CanvasMarks {
                open: false,
                ..first.clone()
            }
    };
    let quiet = state.wait_for(|canvas| canvas.marks.iter().all(left));
    quiet.await.unwrap();
    let mut ben = Device::of("Ben", &canvas, &keys[0]).await;
    ben.looks(None, 0).await;
    assert_eq!(
        state.borrow().marks,
        std::slice::from_ref(&first),
        "he only looks"
    );
    ben.says(change("sheet", &[3], &[])).await;
    let news = state.wait_for(|canvas| canvas.marks.iter().all(|marks| marks.at > first.at));
    news.await.unwrap();
}
