use serde_json::{Value, json};

use super::*;

struct App {
    stage: Value,
    saved: Saved,
}

impl App {
    fn new() -> Self {
        Self {
            stage: json!({}),
            saved: Saved::default(),
        }
    }

    fn act(&mut self, action: Value) -> Vec<Effect> {
        let stage = serde_json::from_value(self.stage.clone()).unwrap();
        let step = step(stage, serde_json::from_value(action).unwrap());
        self.stage = serde_json::to_value(&step.stage).unwrap();
        self.saved = step.saved;
        step.effects
    }

    fn account(&mut self, saved: &Saved) {
        let mut action = json!(saved);
        action["type"] = json!("account");
        self.act(action);
    }

    fn list(&mut self, sessions: &[Value]) -> Vec<String> {
        self.act(json!({"type": "sessions", "sessions": sessions}))
            .into_iter()
            .flat_map(|effect| match effect {
                Effect::Arrived { ids } => ids,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn show(&mut self, id: &str) -> Vec<Effect> {
        self.act(json!({"type": "show", "id": id, "origin": {"owner": "ana", "host": "mini"}}))
    }

    fn does(&mut self, kind: &str, id: &str) {
        assert_eq!(self.act(json!({"type": kind, "id": id})), []);
    }

    fn staged(&self) -> Vec<&str> {
        self.stage["staged"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap())
            .collect()
    }

    fn selected(&self) -> Option<&str> {
        self.stage["selected"].as_str()
    }
}

fn on_mini(id: &str) -> Value {
    json!({"id": id, "owner": "ana", "host": "mini"})
}

fn again(id: &str, before: &str) -> Value {
    json!({"id": id, "owner": "ana", "host": "mini", "restoredFrom": before})
}

#[test]
fn a_session_follows_no_restart_on_another_computer_of_another_person_or_after_a_close() {
    let mut app = App::new();
    app.account(&Saved::default());
    app.list(&[on_mini("ended"), on_mini("closed"), on_mini("kept")]);
    app.show("ended");
    app.show("closed");
    app.show("kept");
    app.does("closing", "closed");
    app.does("closing", "kept");
    app.does("notClosing", "kept");
    app.list(&[on_mini("ended")]);
    app.list(&[]);

    let elsewhere =
        json!({"id": "elsewhere", "owner": "ana", "host": "air", "restoredFrom": "ended"});
    let of_another =
        json!({"id": "of another", "owner": "bob", "host": "mini", "restoredFrom": "ended"});
    let mut out_of_sight = again("out of sight", "ended");
    out_of_sight["hidden"] = json!(true);
    let refused = [elsewhere, of_another, again("reopened", "closed")];
    assert_eq!(app.list(&refused), [] as [&str; 0]);
    assert_eq!(app.staged(), [] as [&str; 0]);

    let mut listed = refused.to_vec();
    listed.push(again("kept 2", "kept"));
    assert_eq!(app.list(&listed), ["kept 2"]);
    listed.push(out_of_sight);
    assert_eq!(app.list(&listed), [] as [&str; 0]);
    assert_eq!(app.staged(), ["kept 2"]);
}

/// The terminal of the selected session takes the keyboard by itself, and then says that the person is in it.
fn gives_the_keyboard(app: &mut App) {
    if let Some(selected) = app.selected().map(str::to_owned) {
        app.does("select", &selected);
    }
}

#[test]
fn a_start_brings_back_the_session_that_stood_in_front_and_no_other_gets_the_keyboard() {
    for layout in ["single", "grid"] {
        let mut app = App::new();
        app.act(json!({"type": "layout", "layout": layout}));
        app.list(&[on_mini("other"), on_mini("work")]);
        app.show("other");
        app.show("work");

        let mut restarted = App::new();
        restarted.act(json!({"type": "layout", "layout": layout}));
        restarted.account(&app.saved);
        restarted.list(&[on_mini("other")]);
        gives_the_keyboard(&mut restarted);
        assert_eq!(restarted.saved.selected.as_deref(), Some("work"));
        restarted.list(&[on_mini("other"), again("work 2", "work")]);
        assert_eq!(restarted.selected(), Some("work 2"));
    }
}

#[test]
fn a_session_that_starts_again_elsewhere_loses_the_keyboard_to_no_other_one() {
    for layout in ["single", "grid"] {
        let here = |id: &str| json!({"id": id, "local": true});
        let mut app = App::new();
        app.act(json!({"type": "layout", "layout": layout}));
        app.list(&[here("other"), here("next"), on_mini("work")]);
        app.show("other");
        app.show("next");
        app.show("work");
        app.list(&[here("other"), here("next")]);
        assert_eq!(app.selected(), None);
        app.does("dismiss", "other");
        assert_eq!((app.staged(), app.selected()), (vec!["next"], None));
        app.list(&[here("other"), here("next"), again("work 2", "work")]);
        assert_eq!(app.selected(), Some("work 2"));

        app.does("select", "next");
        app.list(&[here("other"), again("work 2", "work")]);
        assert_eq!(app.selected(), Some("work 2"));
    }
}

#[test]
fn restarting_restores_the_selected_sessions_canvas_before_its_contents_arrive() {
    for layout in ["single", "grid"] {
        let mut app = App::new();
        app.account(&Saved::default());
        app.act(json!({"type": "layout", "layout": layout}));
        app.list(&[on_mini("other"), on_mini("work")]);
        app.show("other");
        app.show("work");
        app.act(json!({"type": "canvas", "id": "work", "showsCanvas": true}));

        let mut restarted = App::new();
        restarted.act(json!({"type": "layout", "layout": layout}));
        restarted.account(&app.saved);
        restarted.list(&[on_mini("other")]);
        assert!(restarted.stage["canvas"].is_null());

        let mut work = again("work 2", "work");
        work["local"] = json!(true);
        restarted.list(&[on_mini("other"), work.clone()]);
        assert_eq!(restarted.selected(), Some("work 2"));
        assert_eq!(restarted.stage["canvas"], "work 2");
        assert_eq!(restarted.stage["focused"], "work 2");
        work["showsCanvas"] = json!(true);
        restarted.list(&[on_mini("other"), work.clone()]);
        assert_eq!(restarted.stage["canvas"], "work 2");

        restarted.act(json!({"type": "hideCanvas"}));
        let mut closed = App::new();
        closed.account(&restarted.saved);
        closed.list(&[work]);
        assert!(closed.stage["canvas"].is_null());
    }
}

#[test]
fn a_remote_canvas_and_pin_survive_both_restarts_only_on_the_same_host() {
    for away in [false, true] {
        let mut app = App::new();
        app.list(&[on_mini("work"), on_mini("other")]);
        app.show("work");
        app.show("other");
        app.does("canvas", "work");
        app.act(json!({"type":"pin","id":"work","origin":{"owner":"ana","host":"mini"}}));
        if away {
            app.list(&[on_mini("other")]);
        }
        let mut restarted = App::new();
        restarted.account(&app.saved);
        let mut wrong_owner = again("someone else", "work");
        wrong_owner["owner"] = json!("bob");
        let mut wrong_host = again("elsewhere", "work");
        wrong_host["host"] = json!("air");
        let mut listed = vec![on_mini("other"), wrong_owner, wrong_host];
        restarted.list(&listed);
        assert_eq!(restarted.staged(), ["other"]);
        assert!(restarted.stage["canvas"].is_null());
        assert_eq!(restarted.saved.pins, ["work"]);

        let mut returned = App::new();
        returned.account(&restarted.saved);
        listed.push(again("work 2", "work"));
        returned.list(&listed);
        assert_eq!(returned.staged(), ["work 2", "other"]);
        assert_eq!(returned.stage["canvas"], "work 2");
        assert_eq!(returned.saved.pins, ["work 2"]);
    }
}

#[test]
fn a_remote_replacement_cannot_steal_focus_after_a_choice_or_account_change() {
    let mut app = App::new();
    app.show("other");
    app.show("work");
    app.does("canvas", "work");
    let mut restarted = App::new();
    restarted.account(&app.saved);
    restarted.list(&[on_mini("other")]);
    restarted.does("select", "other");
    restarted.list(&[on_mini("other"), again("work 2", "work")]);
    assert_eq!(restarted.staged(), ["other", "work 2"]);
    assert_eq!(restarted.selected(), Some("other"));
    assert!(restarted.stage["canvas"].is_null());

    restarted.account(&Saved::default());
    restarted.list(&[again("work 3", "work 2")]);
    assert!(restarted.staged().is_empty());
    assert!(restarted.stage["canvas"].is_null());
}

#[test]
fn arranging_visible_pins_keeps_them_in_the_saved_list() {
    let mut app = App::new();
    app.does("pin", "first");
    for i in 1..MOST_SAVED_PINS {
        app.does("pin", &format!("closed {i}"));
    }
    app.does("pin", "last");
    app.act(json!({"type": "arrangePins", "ids": ["last", "first"]}));
    assert!(app.saved.pins.ends_with(&["last".into(), "first".into()]));
}
