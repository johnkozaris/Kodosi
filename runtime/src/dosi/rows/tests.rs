use super::*;
use crate::{
    canvas::{Canvas, CanvasItem, CanvasKind},
    dosi::CanvasTarget,
};

fn item(id: &str, computer: Option<&str>, body: DosiBody) -> DosiItem {
    DosiItem {
        id: id.to_owned(),
        turn: "turn".to_owned(),
        at: 0,
        body,
        computer: computer.map(str::to_owned),
    }
}

fn text(words: &str) -> DosiBody {
    DosiBody::Text {
        text: words.to_owned(),
        live: false,
        emotion: None,
    }
}

fn question(answer: Option<&str>) -> DosiBody {
    DosiBody::Question {
        question: "Which one?".to_owned(),
        options: Vec::new(),
        keys: Vec::new(),
        multiple: false,
        terminal: None,
        answer: answer.map(|answer| vec![answer.to_owned()]),
    }
}

fn shows(key: &str, device: Option<&str>, status: Status) -> DosiBody {
    DosiBody::Tool {
        action: Deed::Show,
        target: Some(DosiTarget {
            kind: Target::File,
            value: "report.md".to_owned(),
            canvas: Some(CanvasTarget {
                key: key.to_owned(),
                device: device.map(str::to_owned),
            }),
        }),
        text: None,
        status,
        output: None,
        words: None,
    }
}

fn canvas_of(device: &str, files: &[(&str, bool)]) -> SessionEntry {
    SessionEntry {
        id: format!("canvas of {device}"),
        dosi: true,
        is_owner: true,
        kind: SessionKind::Remote,
        host_device_id: Some(device.to_owned()),
        host_name: Some("Desk".to_owned()),
        canvas: Some(Canvas {
            items: files
                .iter()
                .map(|&(key, missing)| CanvasItem {
                    key: key.to_owned(),
                    recovered_path: None,
                    name: "Report".to_owned(),
                    kind: CanvasKind::Page,
                    has_preview: false,
                    view: None,
                    revision: 1,
                    bytes: 1,
                    changed: 1,
                    missing,
                })
                .collect(),
            ..Canvas::default()
        }),
        ..SessionEntry::default()
    }
}

#[test]
fn a_file_opens_only_on_the_persons_own_canvas_of_the_computer_that_showed_it() {
    let desk = canvas_of("desk", &[("/one/report.md", false), ("/gone.md", true)]);
    let shown = |step: &DosiItem, canvases: &[SessionEntry]| {
        place(step, canvases).map(|place| (place.session, place.name))
    };
    let there = item(
        "a",
        Some("Desk"),
        shows("/one/report.md", Some("desk"), Status::Done),
    );
    let found = Some(("canvas of desk".to_owned(), Some("Report".to_owned())));
    assert_eq!(shown(&there, std::slice::from_ref(&desk)), found);
    let line =
        |step: &DosiItem, canvases: &[SessionEntry]| rows(&[step], None, canvases).remove(0).canvas;
    let own = Some("canvas of desk".to_owned());
    assert_eq!(line(&there, std::slice::from_ref(&desk)), own);
    let elsewhere = item("b", Some("Attic"), text("See /two/report.md"));
    assert_eq!(line(&elsewhere, std::slice::from_ref(&desk)), None);
    for (key, device, status) in [
        ("/one/report.md", Some("desk"), Status::Failed),
        ("/one/report.md", Some(""), Status::Done),
        ("/one/report.md", Some("elsewhere"), Status::Done),
        ("/one/report.md", None, Status::Done),
        ("/three/report.md", Some("desk"), Status::Done),
        ("/gone.md", Some("desk"), Status::Done),
        ("browser", Some("desk"), Status::Done),
    ] {
        let step = item("a", Some("Desk"), shows(key, device, status));
        assert_eq!(shown(&step, std::slice::from_ref(&desk)), None, "{key}");
    }
    let shared = SessionEntry {
        is_owner: false,
        ..desk.clone()
    };
    let session = SessionEntry {
        dosi: false,
        ..desk.clone()
    };
    for canvases in [vec![shared], vec![session], vec![desk.clone(), desk]] {
        assert_eq!(shown(&there, &canvases), None);
        assert_eq!(line(&there, &canvases), None);
    }
}

#[test]
fn replies_and_questions_keep_their_items_when_work_folds() {
    let desk = canvas_of("desk", &[("file", false)]);
    let file = || shows("file", Some("desk"), Status::Done);
    let person = DosiBody::Person {
        text: "Go".to_owned(),
        attachments: Vec::new(),
    };
    let items = [
        item("0", None, person),
        item("1", Some("a"), text("First")),
        item("2", Some("desk"), file()),
        item("3", Some("desk"), question(Some("This"))),
        item("4", Some("desk"), file()),
        item("5", Some("desk"), question(None)),
        item("6", Some("desk"), text("Last")),
        item("7", Some("desk"), text("")),
    ];
    let items = items.iter().collect::<Vec<_>>();
    let lines = |running| {
        rows(&items, running, std::slice::from_ref(&desk))
            .into_iter()
            .map(|row| (row.kind, row.items.concat(), row.start.unwrap_or_default()))
            .collect::<Vec<_>>()
    };
    let line = |kind, items: &str, start: &str| (kind, items.to_owned(), start.to_owned());
    use DosiRowKind::{File, Footer, Item, Work};
    assert_eq!(
        lines(Some("turn")),
        [
            line(Item, "0", "0"),
            line(Item, "1", "1"),
            line(File, "24", "2"),
            line(Work, "3", ""),
            line(Item, "5", ""),
            line(Work, "6", ""),
            line(Item, "7", ""),
        ]
    );
    assert_eq!(
        lines(None),
        [
            line(Item, "0", "0"),
            line(Item, "1", "1"),
            line(Work, "3", "2"),
            line(Item, "6", ""),
            line(File, "24", ""),
            line(Footer, "6", ""),
            line(Item, "5", ""),
        ]
    );
}
