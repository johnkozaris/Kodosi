use serde_json::{Value, json};

use super::*;

fn stepped(view: &mut Value, action: Value) -> Value {
    let taken = step(
        serde_json::from_value::<View>(view.take()).unwrap(),
        serde_json::from_value(action).unwrap(),
    );
    let mut step = serde_json::to_value(taken).unwrap();
    *view = step["view"].take();
    step
}

fn files(keys: &[&str]) -> Value {
    let files = keys
        .iter()
        .zip(1..)
        .map(|(key, changed)| json!({"key": key, "changed": changed}));
    json!({"files": files.collect::<Vec<_>>()})
}

#[test]
fn closing_the_shown_file_keeps_the_person_in_files_on_the_tab_beside_it() {
    let mut view = json!({});
    let observe = |canvas: Value| json!({"type": "observe", "canvas": canvas, "started": 100, "connected": false});
    let mut held = files(&["a", "b", "c"]);
    held["browser"] = json!(900);
    stepped(&mut view, observe(held.clone()));
    let drawn = stepped(&mut view, json!({"type": "pick", "key": "b"}))["drawn"].take();
    assert_eq!(drawn["current"], "b");

    held["files"] = files(&["a", "c"])["files"].take();
    assert_eq!(
        stepped(&mut view, observe(held.clone()))["drawn"]["current"],
        "a"
    );
    held["files"] = files(&["c"])["files"].take();
    assert_eq!(
        stepped(&mut view, observe(held.clone()))["drawn"]["current"],
        "c"
    );
    held["files"] = json!([]);
    assert_eq!(
        stepped(&mut view, observe(held))["drawn"]["current"],
        "browser"
    );
}

#[test]
fn another_computers_canvas_is_followed_from_what_it_first_said_whatever_its_clock() {
    for host_time in [1_000_u64, 20_000] {
        let mut view = json!({});
        let held = |at: u64| {
            json!({"type": "observe", "connected": true, "canvas": {
                "files": [{"key": "plan.md", "changed": at}], "open": {"key": "plan.md", "at": at},
            }})
        };
        let follow = json!({"type": "follow", "open": false, "opens": false});
        stepped(&mut view, held(host_time));
        let first = stepped(&mut view, follow.clone());
        assert_eq!(
            (&first["arrived"], &first["drawn"]["new"]),
            (&Value::Null, &json!([]))
        );

        stepped(&mut view, held(host_time + 1));
        let next = stepped(&mut view, follow.clone());
        assert_eq!(
            (&next["arrived"], &next["drawn"]["new"]),
            (&json!("plan.md"), &json!(["plan.md"]))
        );
        assert_eq!(stepped(&mut view, follow)["arrived"], Value::Null);
    }
}

#[test]
fn a_change_never_reopens_a_canvas_the_person_closed_but_a_show_does() {
    let mut view = json!({});
    let held = |change: u64, open: u64| {
        json!({"type": "observe", "started": 10, "connected": false, "canvas": {
            "files": [{"key": "plan.md", "changed": change.max(open)}],
            "change": {"key": "plan.md", "at": change}, "open": {"key": "plan.md", "at": open},
        }})
    };
    let follow = json!({"type": "follow", "open": false, "opens": true});
    stepped(&mut view, held(1, 2));
    stepped(&mut view, json!({"type": "shut"}));
    stepped(&mut view, held(20, 2));
    assert_eq!(stepped(&mut view, follow.clone())["revealed"], false);
    stepped(&mut view, held(20, 30));
    assert_eq!(stepped(&mut view, follow)["revealed"], true);
}

#[test]
fn a_press_while_a_browser_starts_stays_the_persons_choice() {
    let observe = |browser: bool, change: u64| {
        let mut held = files(&["a", "b"]);
        held["change"] = json!({"key": "a", "at": change});
        if browser {
            held["browser"] = json!(900);
        }
        json!({"type": "observe", "canvas": held, "started": 100, "connected": false})
    };
    let asked = json!({"type": "expect", "kind": "browser"});

    let mut view = json!({});
    stepped(&mut view, observe(false, 0));
    stepped(&mut view, asked.clone());
    stepped(&mut view, json!({"type": "pick", "key": "b"}));
    assert_eq!(
        stepped(&mut view, observe(true, 0))["drawn"]["current"],
        "b"
    );

    let mut view = json!({});
    stepped(&mut view, observe(false, 0));
    stepped(&mut view, asked);
    stepped(&mut view, json!({"type": "shut"}));
    stepped(&mut view, observe(true, 0));
    stepped(&mut view, observe(true, 500));
    let follow = json!({"type": "follow", "open": false, "opens": true});
    assert_eq!(stepped(&mut view, follow)["revealed"], false);
}

#[test]
fn choosing_empty_files_stays_in_files_while_the_browser_changes() {
    let mut view = json!({});
    let observe = |browser, files: Value| {
        json!({"type": "observe", "connected": true,
        "canvas": {"browser":browser, "files":files}})
    };
    stepped(&mut view, observe(1, json!([])));
    stepped(&mut view, json!({"type": "show", "kind": "files"}));
    let next = stepped(&mut view, observe(2, json!([])));
    assert_eq!(next["drawn"]["emptyFiles"], true);
    assert!(next["drawn"]["current"].is_null());
    let pending = stepped(&mut view, json!({"type": "expect", "kind": "screen"}));
    assert_eq!(pending["drawn"]["opening"], true);
    assert_eq!(pending["drawn"]["emptyFiles"], false);
    let failed = stepped(&mut view, json!({"type": "expect"}));
    assert_eq!(failed["drawn"]["emptyFiles"], true);
    let shut = stepped(&mut view, json!({"type": "shut"}));
    assert_eq!(shut["drawn"]["emptyFiles"], false);

    stepped(&mut view, json!({"type": "show", "kind": "files"}));
    let added = stepped(&mut view, observe(3, files(&["report"])["files"].take()));
    assert_eq!(added["drawn"]["current"], "report");
    assert_eq!(added["drawn"]["emptyFiles"], false);
}

#[test]
fn a_question_about_the_canvas_carries_no_terminal_control_or_hidden_character() {
    let key = "/work/plan\u{1b}[2J.md";
    let words = " round\neach\u{1b}[2J \u{202e}line\r\u{200b}";
    let asked = question(key, "", words);
    assert_eq!(
        asked,
        "About /work/plan\\u{1B}[2J.md: \"round each [2J line\" "
    );
    assert_eq!(
        question("browser", "", "\u{7}"),
        "About the shared browser: "
    );
    assert_eq!(
        question("screen", "", ""),
        "About the screen of this computer: "
    );
    let long = question("browser", "https://example.com/a\nb", &"é ".repeat(2000));
    assert!(long.starts_with("About https://example.com/a\\u{A}b: \"é é"));
    assert_eq!(long.chars().filter(|letter| *letter == 'é').count(), 300);
    assert!(!long.chars().any(crate::links::is_hidden));
}
