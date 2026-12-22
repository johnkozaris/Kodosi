use std::{path::Path, sync::Mutex};

use serde_json::json;

use super::{downloads::deliver, *};
use crate::{
    engine::ATTACH_LIMIT,
    message::{Act, Input, ToViewer},
};

fn live() -> Live {
    let adblock = Arc::new(AdblockControl::new(crate::Privacy::default(), None));
    let watch = adblock.watch();
    Live::new(
        Engine::idle(),
        1,
        PathBuf::new(),
        watch::channel(State::default()).0,
        watch::channel(None).0,
        mpsc::channel(1).0.downgrade(),
        adblock,
        watch,
    )
}

async fn join_of(live: &mut Live, id: &str, person: &str) -> Pipe {
    join_from(live, id, person, false).await
}

async fn watching(live: &mut Live, id: &str) -> Pipe {
    watching_of(live, id, id).await
}

async fn watching_of(live: &mut Live, id: &str, person: &str) -> Pipe {
    let pipe = join_of(live, id, person).await;
    rejoin(live, id, view(800, 600)).await;
    pipe
}

async fn join_from(live: &mut Live, id: &str, person: &str, local: bool) -> Pipe {
    let viewer = Viewer {
        id: id.to_owned(),
        person: person.to_owned(),
        name: person.to_owned(),
        local,
    };
    let (pipe, join) = Pipe::new(viewer, mpsc::channel(1).0);
    live.handle(join).await;
    pipe
}

fn newest(pipe: &Pipe) -> Option<State> {
    match pipe.mailbox.take()? {
        ToViewer::State(state) => Some(*state),
        ToViewer::Motion { .. } => panic!("expected a window snapshot"),
    }
}

fn copied(pipe: &Pipe) -> Option<String> {
    newest(pipe).and_then(|state| state.copied)
}

async fn say(live: &mut Live, viewer: &str, input: serde_json::Value) {
    let message = serde_json::from_value(json!({ "type": "input", "input": input })).unwrap();
    live.handle(Event::Message {
        seat: live.seats[viewer].number,
        viewer: viewer.to_owned(),
        message,
    })
    .await;
}

async fn press(live: &mut Live, viewer: &str) {
    let press = json!({ "kind": "mouse", "action": "press", "x": 1, "y": 1, "button": "left", "clicks": 1 });
    say(live, viewer, press).await;
}

fn view(width: u32, height: u32) -> Size {
    Size {
        width,
        height,
        scale: 2.0,
    }
}

async fn rejoin(live: &mut Live, viewer: &str, size: Size) {
    watch(live, viewer, size, false).await;
}

async fn watch(live: &mut Live, viewer: &str, size: Size, opened: bool) {
    watch_hosting(live, viewer, size, opened, false).await;
}

async fn watch_hosting(live: &mut Live, viewer: &str, size: Size, opened: bool, layer: bool) {
    live.handle(Event::Message {
        seat: live.seats[viewer].number,
        viewer: viewer.to_owned(),
        message: ToWindow::Watch {
            size,
            viewing: Viewing::default(),
            opened,
            layer,
            chooser: None,
        },
    })
    .await;
}

async fn open_chooser(live: &mut Live, node: i64, several: bool) {
    live.engine
        .attached(&json!({"sessionId":"page","targetInfo":{"targetId":"tab"}}));
    live.tabs(
        vec![EngineTab {
            id: 1,
            window: 1,
            target: Some("tab".to_owned()),
            title: String::new(),
            address: "about:blank".to_owned(),
            selection: Some(1),
            loading: false,
            dialog: None,
            blocked: 0,
        }],
        Some(1),
    );
    live.handle(Event::Chooser {
        session: "page".to_owned(),
        node,
        several,
    })
    .await;
    live.publish();
}

#[tokio::test]
async fn file_chooser_rejects_a_late_cancellation_or_a_different_viewer() {
    let mut live = live();
    let ana = watching(&mut live, "ana").await;
    let bob = watching(&mut live, "bob").await;
    open_chooser(&mut live, 1, true).await;
    let first = serde_json::to_value(newest(&ana).unwrap().chooser.unwrap()).unwrap();
    assert!(newest(&bob).unwrap().chooser.is_none());
    open_chooser(&mut live, 2, true).await;
    let second = serde_json::to_value(newest(&ana).unwrap().chooser.unwrap()).unwrap();
    let cancel = |id: &serde_json::Value| json!({"kind": "files", "chooser": id, "paths": []});
    say(&mut live, "ana", cancel(&first["id"])).await;
    assert!(live.chooser.is_some());
    assert_ne!(first["id"], second["id"]);
    say(&mut live, "bob", cancel(&second["id"])).await;
    assert!(live.chooser.is_some());
    assert!(live.in_control("ana"));
    say(&mut live, "ana", cancel(&second["id"])).await;
    assert!(live.chooser.is_none());
}

#[tokio::test]
async fn file_chooser_does_not_follow_control_or_a_reconnected_viewer() {
    let mut live = live();
    let _ana = watching(&mut live, "ana").await;
    let bob = watching(&mut live, "bob").await;
    open_chooser(&mut live, 1, true).await;
    press(&mut live, "bob").await;
    live.publish();
    assert!(newest(&bob).unwrap().chooser.is_none());
    open_chooser(&mut live, 2, true).await;
    let other = watching(&mut live, "bob").await;
    assert!(newest(&other).unwrap().chooser.is_none());
}

async fn offer(live: &mut Live, path: &Path) -> Option<String> {
    let (reply, answer) = oneshot::channel();
    live.handle(Event::PageFile {
        path: path.to_owned(),
        reply,
    })
    .await;
    answer.await.unwrap()
}

#[tokio::test]
async fn file_chooser_resolves_only_the_current_staged_selection_in_order() {
    let folder = tempfile::tempdir().unwrap();
    let a = folder.path().join("a.txt");
    let b = folder.path().join("b.txt");
    tokio::fs::write(&a, "first").await.unwrap();
    tokio::fs::write(&b, "second").await.unwrap();
    let mut live = live();
    let _ana = watching(&mut live, "ana").await;
    assert!(offer(&mut live, &a).await.is_none());
    open_chooser(&mut live, 1, true).await;
    let key_a = offer(&mut live, &a).await.unwrap();
    let key_b = offer(&mut live, &b).await.unwrap();
    let waiting = live.chooser.as_ref().unwrap();
    assert_ne!(key_a, key_b);
    assert!(!key_a.contains("a.txt"));
    let keys = [key_b.clone(), key_a.clone()];
    assert_eq!(waiting.selected(&keys).unwrap(), [b.as_path(), a.as_path()]);
    assert!(waiting.selected(&[key_a.clone(), key_a.clone()]).is_none());
    assert!(waiting.selected(&[a.display().to_string()]).is_none());
    let id = waiting.chooser.id.clone();
    say(
        &mut live,
        "ana",
        json!({"kind":"files", "chooser":id, "paths":keys}),
    )
    .await;
    assert!(live.chooser.is_none());

    open_chooser(&mut live, 2, false).await;
    let id = live.chooser.as_ref().unwrap().chooser.id.clone();
    let old = offer(&mut live, &a).await.unwrap();
    let second = offer(&mut live, &b).await.unwrap();
    say(
        &mut live,
        "ana",
        json!({"kind":"files", "chooser":id, "paths":[old, second]}),
    )
    .await;
    assert!(live.chooser.is_some());
    open_chooser(&mut live, 3, true).await;
    let id = live.chooser.as_ref().unwrap().chooser.id.clone();
    assert!(
        serde_json::from_value::<ToWindow>(
            json!({"type":"input", "input":{"kind":"files","paths":[]}})
        )
        .is_err()
    );
    say(
        &mut live,
        "ana",
        json!({"kind":"files","chooser":id,"paths":[old]}),
    )
    .await;
    assert!(live.chooser.is_some());
    let current = offer(&mut live, &b).await.unwrap();
    say(
        &mut live,
        "ana",
        json!({"kind":"files","chooser":id,"paths":[current]}),
    )
    .await;
    assert!(live.chooser.is_none());
}

#[tokio::test]
async fn file_chooser_expires_on_navigation_or_an_agent_taking_over() {
    let mut live = live();
    let _ana = watching(&mut live, "ana").await;
    open_chooser(&mut live, 1, true).await;
    let mut next = live.reported.clone();
    next[0].address = "about:blank#new".to_owned();
    live.tabs(next, Some(1));
    assert!(live.chooser.is_none());
    open_chooser(&mut live, 2, true).await;
    live.driven(false);
    assert!(live.chooser.is_some());
    live.driven(true);
    assert!(live.chooser.is_none());
    open_chooser(&mut live, 3, true).await;
    assert!(live.chooser.is_none());
}

#[tokio::test]
async fn file_chooser_can_resume_after_the_system_picker_pauses_a_phone() {
    let mut live = live();
    let phone = watching_of(&mut live, "old", "ana").await;
    let other = watching(&mut live, "bob").await;
    open_chooser(&mut live, 1, true).await;
    let id = newest(&phone).unwrap().chooser.unwrap().id;
    live.handle(Event::Leave {
        viewer: "old".to_owned(),
        seat: phone.connection.seat(),
    })
    .await;
    let resume = || ToWindow::Watch {
        size: view(800, 600),
        viewing: Viewing::default(),
        opened: false,
        layer: false,
        chooser: Some(id.clone()),
    };
    live.message("bob", resume());
    assert!(newest(&other).unwrap().chooser.is_none());
    let back = watching_of(&mut live, "new", "ana").await;
    assert!(newest(&back).unwrap().chooser.is_none());
    live.message("new", resume());
    assert_eq!(newest(&back).unwrap().chooser.unwrap().id, id);
    let key = offer(&mut live, Path::new("one")).await.unwrap();
    say(
        &mut live,
        "new",
        json!({"kind":"files","chooser":id,"paths":[key]}),
    )
    .await;
    assert!(live.chooser.is_none());
}

#[tokio::test]
async fn an_old_pipe_cannot_resize_the_new_view_of_the_same_browser() {
    let mut live = live();
    let old = watching(&mut live, "phone").await;
    let current = watching(&mut live, "phone").await;
    let size = live.seats["phone"].size;
    live.handle(Event::Message {
        viewer: "phone".to_owned(),
        seat: old.connection.seat(),
        message: ToWindow::Size {
            size: view(1024, 768),
        },
    })
    .await;
    assert_eq!(live.seats["phone"].number, current.connection.seat());
    assert_eq!(live.seats["phone"].size, size);
}

#[tokio::test]
async fn a_copy_stays_with_the_viewer_who_asked_and_not_after_an_agent_command() {
    let mut live = live();
    let ana = watching(&mut live, "ana").await;
    let bob = watching(&mut live, "bob").await;
    press(&mut live, "ana").await;
    press(&mut live, "bob").await;
    let copy = json!({ "kind": "key", "action": "down", "key": "c", "code": "KeyC", "keyCode": 67, "modifiers": 4 });
    say(&mut live, "ana", copy).await;
    live.handle(Event::Copied("word".to_owned())).await;
    live.publish();
    assert_eq!(copied(&ana).as_deref(), Some("word"));
    assert_eq!(copied(&bob), None);

    live.driven(true);
    live.handle(Event::Copied("agent-secret".to_owned())).await;
    live.publish();
    assert_eq!(copied(&ana), None);
    assert_eq!(copied(&bob), None);
}

fn open_tab(id: i64) -> Event {
    Event::Tabs {
        tabs: vec![EngineTab {
            id,
            window: 1,
            target: None,
            title: String::new(),
            address: String::new(),
            selection: Some(1),
            loading: false,
            dialog: None,
            blocked: 0,
        }],
        active: Some(id),
    }
}

fn attached(engine: &Engine, id: i64) -> EngineTab {
    let target = format!("target{id}");
    engine.attached(&json!({
        "sessionId": format!("session{id}"),
        "targetInfo": {"targetId": target},
    }));
    let Event::Tabs { mut tabs, .. } = open_tab(id) else {
        unreachable!()
    };
    let mut tab = tabs.pop().unwrap();
    tab.target = Some(target);
    tab
}

fn navigate(live: &mut Live) {
    live.input(
        "phone",
        Input::Browser(Act::Open {
            address: "https://example.org/arrival".to_owned(),
        }),
    );
}

fn destinations(messages: &mut mpsc::Receiver<String>) -> Vec<String> {
    let mut pages = Vec::new();
    while let Ok(text) = messages.try_recv() {
        let command: serde_json::Value = serde_json::from_str(&text).unwrap();
        if command["method"] == "Page.navigate" {
            assert_eq!(command["params"]["url"], "https://example.org/arrival");
            pages.push(command["sessionId"].as_str().unwrap().to_owned());
        }
    }
    pages
}

#[tokio::test]
async fn a_new_address_waits_for_its_own_tab_even_when_a_popup_appears_first() {
    let mut live = live();
    let (engine, mut commands, mut messages) = Engine::idle_with_queues();
    let mut tabs = vec![attached(&engine, 1)];
    live.engine = engine;
    live.tabs(tabs.clone(), Some(1));
    live.input("phone", Input::Browser(Act::NewTab));
    navigate(&mut live);
    let ToEngine::NewTab { ask: Some(ask), .. } = commands.try_recv().unwrap() else {
        panic!("expected a new tab request")
    };
    tabs.push(attached(&live.engine, 2));
    live.tabs(tabs.clone(), Some(2));
    live.engine.tab_opened(ask, "target3".into());
    live.tick();
    assert!(destinations(&mut messages).is_empty());
    tabs.push(attached(&live.engine, 3));
    live.tabs(tabs, Some(3));
    assert_eq!(destinations(&mut messages), ["session3"]);
}

#[tokio::test]
async fn a_missing_destination_discards_its_address_instead_of_navigating_the_previous_tab() {
    let mut live = live();
    let (engine, _commands, mut messages) = Engine::idle_with_queues();
    let mut tabs = vec![attached(&engine, 1), attached(&engine, 2)];
    live.engine = engine;
    live.tabs(tabs.clone(), Some(1));
    live.input("phone", Input::Browser(Act::Tab { id: "2".into() }));
    navigate(&mut live);
    tabs.pop();
    live.tabs(tabs, Some(1));
    live.tick();
    assert!(destinations(&mut messages).is_empty());
    let control = live.control.as_ref().unwrap();
    assert!(control.navigation.is_none() && control.selection.is_none());
}

fn sent_input(messages: &mut mpsc::Receiver<String>) -> Vec<serde_json::Value> {
    std::iter::from_fn(|| messages.try_recv().ok())
        .map(|text| serde_json::from_str::<serde_json::Value>(&text).unwrap())
        .filter(|message| message["method"].as_str().unwrap().starts_with("Input."))
        .collect()
}

#[tokio::test]
async fn a_question_stays_with_its_page() {
    let mut live = live();
    let (engine, _commands, mut messages) = Engine::idle_with_queues();
    let (front, back) = (attached(&engine, 1), attached(&engine, 2));
    live.engine = engine;
    let asking = |tab: &EngineTab, id: &str| EngineTab {
        dialog: Some(crate::message::Dialog {
            id: id.to_owned(),
            origin: "https://site.example".to_owned(),
            kind: crate::message::DialogKind::Confirm,
            message: "Delete?".to_owned(),
            text: String::new(),
        }),
        ..tab.clone()
    };
    let read = |live: &Live| live.state.dialog.as_ref().map(|dialog| dialog.id.clone());
    live.tabs(vec![front.clone(), asking(&back, "back")], Some(1));
    let _phone = watching(&mut live, "phone").await;
    press(&mut live, "phone").await;
    assert!(!sent_input(&mut messages).is_empty());
    assert!(read(&live).is_none());

    live.tabs(
        vec![asking(&front, "front"), asking(&back, "back")],
        Some(1),
    );
    sent_input(&mut messages);
    press(&mut live, "phone").await;
    assert!(sent_input(&mut messages).is_empty());
    assert_eq!(read(&live).as_deref(), Some("front"));

    live.tabs(vec![front, asking(&back, "back")], Some(2));
    assert_eq!(read(&live).as_deref(), Some("back"));
}

#[tokio::test]
async fn a_context_paste_belongs_to_one_open_menu_on_one_tab_for_one_viewer() {
    let mut live = live();
    let (engine, _commands, mut messages) = Engine::idle_with_queues();
    let tabs = vec![attached(&engine, 1), attached(&engine, 2)];
    live.engine = engine;
    live.tabs(tabs.clone(), Some(1));
    let _phone = watching(&mut live, "phone").await;
    let _other = watching(&mut live, "other").await;
    let paste = |menu| json!({"kind":"paste","menu":menu,"text":"only here"});
    live.context_menu("", None);
    let first = live.state.menu.as_ref().unwrap().id;
    live.tabs(tabs, Some(2));
    live.handle(Event::Context {
        tab: 1,
        selection: "late".to_owned(),
        link: None,
    })
    .await;
    say(&mut live, "phone", paste(first)).await;
    assert!(live.state.menu.is_none());
    live.context_menu("", None);
    let current = live.state.menu.as_ref().unwrap().id;
    say(&mut live, "phone", paste(first)).await;
    say(&mut live, "other", paste(current)).await;
    say(&mut live, "other", json!({"kind":"choose","menu":first})).await;
    assert!(sent_input(&mut messages).is_empty());
    assert!(live.in_control("phone"));
    say(&mut live, "phone", paste(current)).await;
    say(&mut live, "phone", paste(current)).await;
    let sent = sent_input(&mut messages);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["method"], "Input.insertText");
    assert_eq!(sent[0]["sessionId"], "session2");
    assert_eq!(sent[0]["params"]["text"], "only here");
}

#[tokio::test]
async fn another_pointer_stays_visible_without_steering_or_ending_a_drag() {
    let mut live = live();
    let (engine, _commands, mut messages) = Engine::idle_with_queues();
    let tabs = vec![attached(&engine, 1)];
    live.engine = engine;
    live.tabs(tabs, Some(1));
    let _phone = watching(&mut live, "phone").await;
    let _tablet = watching(&mut live, "tablet").await;
    let key = |action| json!({"kind":"key","action":action,"key":"Shift","code":"ShiftLeft","keyCode":16});
    say(&mut live, "phone", key("down")).await;
    press(&mut live, "phone").await;
    let hover = json!({"kind":"mouse","action":"move","x":90,"y":20});
    say(&mut live, "tablet", hover).await;
    live.publish();
    assert!(
        live.state
            .pointers
            .iter()
            .any(|p| p.viewer == "tablet" && p.x == 90.)
    );
    let events = sent_input(&mut messages);
    assert_eq!(events.len(), 2, "{events:?}");

    press(&mut live, "tablet").await;
    let release = json!({"kind":"mouse","action":"release","x":1,"y":1,"button":"left","clicks":1});
    say(&mut live, "phone", release.clone()).await;
    say(&mut live, "phone", key("up")).await;
    say(&mut live, "tablet", release).await;
    let events = sent_input(&mut messages);
    let kinds: Vec<_> = events
        .iter()
        .map(|v| v["params"]["type"].as_str().unwrap_or("cancel"))
        .collect();
    assert_eq!(
        kinds,
        [
            "cancel",
            "mouseMoved",
            "mouseReleased",
            "keyUp",
            "mousePressed",
            "mouseReleased"
        ]
    );
    assert_eq!(events[0]["method"], "Input.cancelDragging");
    assert_eq!(events[1]["params"]["buttons"], 0);
    assert!(events[2]["params"]["x"].as_f64().unwrap() < 0.);
    assert_eq!(events[5]["params"]["x"], 1.);
}

#[tokio::test]
async fn interrupted_buttons_and_keys_end_on_the_original_page() {
    for end in [
        "leave", "replace", "switch", "select", "agent", "cancel", "up",
    ] {
        let mut live = live();
        let (engine, _commands, mut messages) = Engine::idle_with_queues();
        let tabs = vec![attached(&engine, 1), attached(&engine, 2)];
        live.engine = engine;
        live.tabs(tabs.clone(), Some(1));
        let phone = watching(&mut live, "phone").await;
        let _other = watching(&mut live, "other").await;
        let shift = |action| json!({"kind":"key","action":action,"key":"Shift","code":"ShiftLeft","keyCode":16});
        for _ in 0..2 {
            say(&mut live, "phone", shift("down")).await;
        }
        press(&mut live, "phone").await;
        say(&mut live, "other", json!({"kind":"cancelInput"})).await;
        live.driven(false);
        assert_eq!(sent_input(&mut messages).len(), 3);
        assert!(live.in_control("phone"));
        match end {
            "leave" => {
                live.handle(Event::Leave {
                    viewer: "phone".to_owned(),
                    seat: phone.connection.seat(),
                })
                .await;
            }
            "replace" => {
                let _new = watching(&mut live, "phone").await;
            }
            "switch" => {
                live.tabs(tabs, Some(2));
            }
            "select" => {
                live.input("phone", Input::Browser(Act::Tab { id: "2".into() }));
            }
            "agent" => {
                let (ready, done) = oneshot::channel();
                live.handle(Event::Driven {
                    acting: true,
                    ready,
                })
                .await;
                done.await.unwrap();
            }
            "cancel" => say(&mut live, "phone", json!({"kind":"cancelInput"})).await,
            "up" => {
                say(&mut live, "phone", json!({"kind":"mouse","action":"release","x":10,"y":20,"button":"left","clicks":1})).await;
                say(&mut live, "phone", shift("up")).await;
            }
            _ => unreachable!(),
        }
        let events = sent_input(&mut messages);
        assert_eq!(events.len(), if end == "up" { 2 } else { 4 }, "{end}");
        assert!(events.iter().all(|v| v["sessionId"] == "session1"));
        assert_eq!(events[events.len() - 2]["params"]["type"], "mouseReleased");
        assert_eq!(events.last().unwrap()["params"]["type"], "keyUp");
        assert!(live.device.idle());
        if live.seats.contains_key("phone") {
            say(&mut live, "phone", shift("up")).await;
            say(&mut live, "phone", json!({"kind":"cancelInput"})).await;
            assert!(sent_input(&mut messages).is_empty());
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_pending_switch_never_pastes_into_the_old_page_or_replays_after_timeout() {
    let mut live = live();
    let (engine, _commands, mut messages) = Engine::idle_with_queues();
    let tabs = vec![attached(&engine, 1), attached(&engine, 2)];
    live.engine = engine;
    live.tabs(tabs.clone(), Some(1));
    while messages.try_recv().is_ok() {}
    live.input("phone", Input::Browser(Act::Tab { id: "2".into() }));
    let paste = || {
        Input::Device(viewer::Input::Text {
            text: "test".to_owned(),
        })
    };
    live.input("phone", paste());
    navigate(&mut live);
    assert!(messages.try_recv().is_err());
    tokio::time::advance(ATTACH_LIMIT).await;
    live.tabs(tabs, Some(2));
    live.tick();
    assert!(messages.try_recv().is_err());
    live.input("phone", paste());
    let command: serde_json::Value = serde_json::from_str(&messages.try_recv().unwrap()).unwrap();
    assert_eq!(command["method"], "Input.insertText");
    assert_eq!(command["sessionId"], "session2");
}

#[tokio::test]
async fn tab_actions_are_scoped_to_the_current_window() {
    let mut live = live();
    let (engine, mut commands) = Engine::idle_with_commands();
    live.engine = engine;
    live.handle(open_tab(5)).await;
    live.acted("phone");
    for id in ["8", "5"] {
        live.act("phone", Act::Tab { id: id.into() });
        live.act("phone", Act::CloseTab { id: id.into() });
    }
    assert!(matches!(
        commands.try_recv(),
        Ok(ToEngine::Activate { tab: 5 })
    ));
    assert!(matches!(
        commands.try_recv(),
        Ok(ToEngine::CloseTab { tab: 5 })
    ));
    assert!(commands.try_recv().is_err());
}

#[tokio::test]
async fn only_a_view_on_the_browsers_computer_learns_how_to_host_the_page() {
    let mut live = live();
    live.handle(open_tab(5)).await;
    let mac = join_from(&mut live, "mac", "ana", true).await;
    let phone = join_from(&mut live, "phone", "ana", false).await;
    for viewer in ["mac", "phone"] {
        watch_hosting(&mut live, viewer, view(900, 700), true, true).await;
    }
    assert!(!live.seats["phone"].hosts_layer());
    live.show_layer(7, 1);
    assert_eq!(newest(&mac).unwrap().layer, Some(7));
    let remote = newest(&phone).unwrap();
    assert_eq!(
        (remote.layer, remote.layer_process, remote.layer_revision),
        (None, None, None)
    );
}

#[tokio::test]
async fn a_drag_and_a_keystroke_each_allow_one_download() {
    let mut live = live();
    let tab = attached(&live.engine, 1);
    live.tabs(vec![tab], Some(1));
    let phone = watching(&mut live, "phone").await;
    press(&mut live, "phone").await;
    live.download_began("first".into(), "report.pdf".into());
    for action in ["move", "release"] {
        say(
            &mut live,
            "phone",
            json!({
                "kind":"mouse", "action":action, "button":"left", "x":5, "y":5, "clicks":1
            }),
        )
        .await;
        live.download_began(action.into(), "extra.pdf".into());
    }
    for action in ["down", "up"] {
        say(
            &mut live,
            "phone",
            json!({
                "kind":"key", "action":action, "key":"Enter", "code":"Enter", "keyCode":13
            }),
        )
        .await;
        live.download_began(action.into(), "report.pdf".into());
    }
    live.publish();
    let pending = newest(&phone).unwrap().downloads;
    assert_eq!(pending.len(), 2);
    assert_ne!(pending[0].id, pending[1].id);
    assert!(pending.iter().all(|entry| entry.name == "report.pdf"));
    live.delivered("first", None);
    live.delivered("down", Some("report 2.pdf".into()));
    live.publish();
    let saved = newest(&phone).unwrap().downloads;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].id, pending[1].id);
    assert_eq!(saved[0].path, "report 2.pdf");
}

#[tokio::test]
async fn a_download_cannot_leave_the_folder_and_keeps_older_files() {
    let folder = tempfile::tempdir().unwrap();
    let downloads = tempfile::tempdir().unwrap();
    let first = downloads.path().join("first");
    let second = downloads.path().join("second");
    std::fs::write(&first, "one").unwrap();
    std::fs::write(&second, "two").unwrap();
    let (one, two) = tokio::join!(
        deliver(&first, folder.path(), "../../report.pdf"),
        deliver(&second, folder.path(), "report.pdf"),
    );
    let (one, two) = (one.unwrap(), two.unwrap());
    assert_ne!(one, two);
    assert!(folder.path().join("report.pdf").is_file());
    assert!(folder.path().join("report 2.pdf").is_file());
    assert_eq!(std::fs::read_to_string(one).unwrap(), "one");
    assert_eq!(std::fs::read_to_string(two).unwrap(), "two");
}

#[tokio::test]
async fn adblock_toggle_applies_before_reload_and_keeps_excluded_list_out_of_viewer_state() {
    let saved = Arc::new(Mutex::new(Vec::<crate::Privacy>::new()));
    let sink = Arc::clone(&saved);
    let initial = crate::Privacy {
        excluded_hosts: vec!["private.example".to_owned()],
        ..crate::Privacy::default()
    };
    let adblock = Arc::new(AdblockControl::new(
        initial,
        Some(Arc::new(move |privacy| {
            sink.lock().unwrap().push(privacy);
        })),
    ));
    let watch = adblock.watch();
    let (engine, mut commands) = Engine::idle_with_commands();
    let mut live = Live::new(
        engine,
        1,
        PathBuf::new(),
        watch::channel(State::default()).0,
        watch::channel(None).0,
        mpsc::channel(1).0.downgrade(),
        Arc::clone(&adblock),
        watch,
    );
    let viewer = watching(&mut live, "ana").await;
    live.handle(Event::Tabs {
        tabs: vec![EngineTab {
            id: 9,
            window: 1,
            target: None,
            title: "News".to_owned(),
            address: "https://News.Example.com/story".to_owned(),
            selection: Some(1),
            loading: false,
            dialog: None,
            blocked: 14,
        }],
        active: Some(9),
    })
    .await;
    live.publish();
    let first = newest(&viewer).unwrap();
    let encoded = serde_json::to_string(&first).unwrap();
    assert!(!encoded.contains("private.example"));
    assert_eq!(
        first.adblock,
        crate::Adblock {
            enabled: true,
            paused: false,
        }
    );
    assert_eq!(first.tabs[0].blocked, 14);
    while commands.try_recv().is_ok() {}

    say(
        &mut live,
        "ana",
        json!({ "kind": "adblock", "site": true, "enabled": false }),
    )
    .await;

    let updated = newest(&viewer).unwrap();
    assert_eq!(
        updated.adblock,
        crate::Adblock {
            enabled: true,
            paused: true,
        }
    );
    assert_eq!(
        saved.lock().unwrap().last().unwrap().excluded_hosts,
        vec!["news.example.com".to_owned(), "private.example".to_owned()]
    );
    assert_eq!(
        commands.try_recv().unwrap(),
        ToEngine::Adblock {
            enabled: true,
            excluded: vec!["news.example.com".to_owned(), "private.example".to_owned()],
        }
    );
    assert_eq!(commands.try_recv().unwrap(), ToEngine::Reload { tab: 9 });
}
