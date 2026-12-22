use std::{path::Path, sync::Mutex};

use serde_json::{Value, json};
use stream::pipe::Mailbox;

use super::{downloads::deliver, *};
use crate::{
    engine::ATTACH_LIMIT,
    message::{Act, Dialog, DialogKind, Input},
};

/// A window without a browser, and what the browser would hear.
struct Browser {
    live: Live,
    commands: mpsc::Receiver<ToEngine>,
    messages: mpsc::Receiver<String>,
}

fn browser() -> Browser {
    browser_with(Blocker::new(Privacy::default(), None))
}

fn browser_with(blocker: Blocker) -> Browser {
    let (engine, commands, messages) = Engine::idle();
    let privacy = blocker.watch();
    let live = Live::new(
        engine,
        1,
        PathBuf::new(),
        watch::channel(State::default()).0,
        watch::channel(None).0,
        Arc::new(blocker),
        privacy,
    );
    Browser {
        live,
        commands,
        messages,
    }
}

impl Browser {
    fn join(&mut self, id: &str, person: &str, local: bool) -> Watcher {
        let viewer = Viewer {
            id: id.to_owned(),
            person: person.to_owned(),
            name: person.to_owned(),
            local,
        };
        let (pipe, place) = pipe::Pipe::new(viewer, Steps::new(1).0);
        let mailbox = Arc::clone(&place.mailbox);
        self.live.join(place);
        Watcher {
            mailbox,
            _pipe: pipe,
        }
    }

    fn watch(&mut self, id: &str) -> Watcher {
        self.watch_as(id, id, None)
    }

    fn watch_as(&mut self, id: &str, person: &str, chooser: Option<&Value>) -> Watcher {
        let watcher = self.join(id, person, false);
        self.look(id, false, chooser);
        watcher
    }

    fn look(&mut self, id: &str, layer: bool, chooser: Option<&Value>) {
        let watch = json!({
            "type": "watch",
            "size": { "width": 800, "height": 600, "scale": 2.0 },
            "decoders": [],
            "layer": layer,
            "chooser": chooser,
        });
        self.live.said(id, serde_json::from_value(watch).unwrap());
    }

    fn say(&mut self, viewer: &str, input: Value) {
        let input = json!({ "type": "input", "input": input });
        self.live
            .said(viewer, serde_json::from_value(input).unwrap());
    }

    fn press(&mut self, viewer: &str) {
        self.say(viewer, mouse("press"));
    }

    /// A tab whose page can be used.
    fn tab(&self, id: i64) -> EngineTab {
        let target = format!("target{id}");
        self.live.engine.attached(&target, &format!("session{id}"));
        EngineTab {
            id,
            window: 1,
            target: Some(target),
            address: "about:blank".to_owned(),
            ..EngineTab::default()
        }
    }

    /// The browser says that the tabs with these numbers are open, and which is in front.
    fn show(&mut self, tabs: &[i64], front: i64) {
        let tabs = tabs.iter().map(|id| self.tab(*id)).collect();
        self.live.tabs(in_front(tabs, front));
    }

    fn sent_input(&mut self) -> Vec<Value> {
        self.sent(|method| method.starts_with("Input."))
    }

    fn sent(&mut self, wanted: impl Fn(&str) -> bool) -> Vec<Value> {
        std::iter::from_fn(|| self.messages.try_recv().ok())
            .map(|text| serde_json::from_str::<Value>(&text).unwrap())
            .filter(|message| wanted(message["method"].as_str().unwrap()))
            .collect()
    }
}

fn in_front(mut tabs: Vec<EngineTab>, front: i64) -> Vec<EngineTab> {
    for tab in &mut tabs {
        tab.selection = (tab.id == front).then_some(1);
    }
    tabs
}

struct Watcher {
    mailbox: Arc<Mailbox<State, Motion>>,
    _pipe: pipe::Pipe<Live>,
}

impl Watcher {
    fn newest(&self) -> Option<Value> {
        viewer::from_json(&self.mailbox.next()?)
    }
}

fn mouse(action: &str) -> Value {
    json!({ "kind": "mouse", "action": action, "x": 1, "y": 1, "button": "left", "clicks": 1 })
}

fn shift(action: &str) -> Value {
    json!({ "kind": "key", "action": action, "key": "Shift", "code": "ShiftLeft", "keyCode": 16 })
}

#[tokio::test]
async fn files_go_only_where_the_one_in_control_was_asked_for_them() {
    let folder = tempfile::tempdir().unwrap();
    let [a, b] = ["a.txt", "b.txt"].map(|name| folder.path().join(name));
    let mut browser = browser();
    let ana = browser.watch("ana");
    let bob = browser.watch("bob");
    browser.show(&[1], 1);
    let ask = |browser: &mut Browser, node| {
        browser.live.open_chooser("session1".to_owned(), node, true);
        browser.live.publish();
    };
    let files = |chooser: &Value, paths: Vec<String>| json!({ "kind": "files", "chooser": chooser, "paths": paths });
    let given = |browser: &mut Browser| browser.sent(|method| method == "DOM.setFileInputFiles");
    assert_eq!(browser.live.offer(a.clone()), None);

    // A late answer, and one of someone else, change nothing.
    ask(&mut browser, 1);
    let old = ana.newest().unwrap()["chooser"]["id"].clone();
    assert!(bob.newest().unwrap().get("chooser").is_none());
    let stale = browser.live.offer(a.clone()).unwrap();
    ask(&mut browser, 2);
    let current = ana.newest().unwrap()["chooser"]["id"].clone();
    let key = browser.live.offer(a.clone()).unwrap();
    let second = browser.live.offer(b.clone()).unwrap();
    assert!(!key.contains("a.txt"));
    for (viewer, chooser, paths) in [
        ("ana", &old, vec![]),
        ("bob", &current, vec![key.clone()]),
        ("ana", &current, vec![stale]),
        ("ana", &current, vec![key.clone(), key.clone()]),
        ("ana", &current, vec![a.display().to_string()]),
    ] {
        browser.say(viewer, files(chooser, paths));
        assert!(browser.live.chooser.is_some());
        assert!(given(&mut browser).is_empty());
    }
    browser.say("ana", files(&current, vec![second, key]));
    let sent = given(&mut browser);
    assert_eq!(sent[0]["params"]["files"], json!([b, a]));
    assert_eq!(sent[0]["params"]["backendNodeId"], 2);
    assert!(browser.live.chooser.is_none());

    // It ends with the page, and when someone else or an agent takes over.
    ask(&mut browser, 3);
    let mut moved = browser.live.tabs.clone();
    moved[0].address = "about:blank#new".to_owned();
    browser.live.tabs(moved);
    assert!(browser.live.chooser.is_none());
    ask(&mut browser, 4);
    browser.press("bob");
    assert!(browser.live.chooser.is_none());
    ask(&mut browser, 5);
    browser.live.driven(true);
    assert!(browser.live.chooser.is_none());
    ask(&mut browser, 6);
    assert!(browser.live.chooser.is_none());
}

#[tokio::test]
async fn a_phone_gets_its_file_chooser_back_after_the_system_picker_paused_it() {
    let mut browser = browser();
    let phone = browser.watch_as("old", "ana", None);
    let other = browser.watch("bob");
    browser.show(&[1], 1);
    browser.live.open_chooser("session1".to_owned(), 1, true);
    browser.live.publish();
    let id = phone.newest().unwrap()["chooser"]["id"].clone();
    browser.live.left("old");
    browser.look("bob", false, Some(&id));
    assert!(other.newest().unwrap().get("chooser").is_none());
    let back = browser.watch_as("new", "ana", None);
    assert!(back.newest().unwrap().get("chooser").is_none());
    browser.look("new", false, Some(&id));
    assert_eq!(back.newest().unwrap()["chooser"]["id"], id);
}

#[tokio::test]
async fn a_copy_stays_with_the_viewer_who_asked_and_not_after_an_agent_command() {
    let mut browser = browser();
    let ana = browser.watch("ana");
    let bob = browser.watch("bob");
    browser.press("ana");
    browser.press("bob");
    let copy = json!({ "kind": "key", "action": "down", "key": "c", "code": "KeyC", "keyCode": 67, "modifiers": 4 });
    browser.say("ana", copy);
    let copied = |browser: &mut Browser, text| {
        browser.live.copy(text);
        browser.live.publish();
        [&ana, &bob].map(|watcher| watcher.newest().unwrap().get("copied").cloned())
    };
    assert_eq!(copied(&mut browser, "word"), [Some(json!("word")), None]);
    browser.live.driven(true);
    assert_eq!(copied(&mut browser, "agent-secret"), [None, None]);
}

#[tokio::test(start_paused = true)]
async fn what_someone_opens_or_pastes_goes_to_the_tab_they_chose_or_nowhere() {
    let open = || {
        Input::Browser(Act::Open {
            address: "https://example.org/arrival".to_owned(),
        })
    };
    let opened = |browser: &mut Browser| {
        let sent = browser.sent(|method| method == "Page.navigate");
        let session = |message: &Value| message["sessionId"].as_str().unwrap().to_owned();
        sent.iter().map(session).collect::<Vec<_>>()
    };
    let nowhere = Vec::<String>::new();

    // A popup comes in front before the new tab does.
    let mut one = browser();
    one.show(&[1], 1);
    one.live.input("phone", Input::Browser(Act::NewTab));
    one.live.input("phone", open());
    let ask = std::iter::from_fn(|| one.commands.try_recv().ok()).find_map(|said| match said {
        ToEngine::NewTab { ask, .. } => Some(ask),
        _ => None,
    });
    one.show(&[1, 2], 2);
    assert_eq!(opened(&mut one), nowhere);
    let mut tabs = vec![one.tab(1), one.tab(2), one.tab(3)];
    tabs[2].ask = ask;
    one.live.tabs(in_front(tabs, 3));
    assert_eq!(opened(&mut one), ["session3"]);

    // The chosen tab goes away.
    let mut two = browser();
    two.show(&[1, 2], 1);
    two.live
        .input("phone", Input::Browser(Act::Tab { id: "2".into() }));
    two.live.input("phone", open());
    two.show(&[1], 1);
    two.live.tick();
    assert_eq!(opened(&mut two), nowhere);

    // The chosen tab does not come in time.
    let mut three = browser();
    three.show(&[1, 2], 1);
    let paste = || {
        Input::Device(viewer::Input::Text {
            text: "test".into(),
        })
    };
    three
        .live
        .input("phone", Input::Browser(Act::Tab { id: "2".into() }));
    three.live.input("phone", paste());
    three.live.input("phone", open());
    assert!(three.sent_input().is_empty());
    tokio::time::advance(ATTACH_LIMIT).await;
    three.show(&[1, 2], 2);
    three.live.tick();
    assert_eq!(opened(&mut three), nowhere);
    three.live.input("phone", paste());
    let sent = three.sent_input();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["sessionId"], "session2");
}

#[tokio::test]
async fn a_question_stays_with_its_page() {
    let mut browser = browser();
    let asking = |mut tab: EngineTab| {
        tab.dialog = Some(Dialog {
            id: format!("question{}", tab.id),
            origin: "https://site.example".to_owned(),
            kind: DialogKind::Confirm,
            message: "Delete?".to_owned(),
            text: String::new(),
        });
        tab
    };
    let shown = |browser: &Browser| {
        let dialog = browser.live.state.dialog.as_ref();
        dialog.map(|dialog| dialog.id.clone())
    };
    let _phone = browser.watch("phone");
    let (front, back) = (browser.tab(1), asking(browser.tab(2)));
    browser
        .live
        .tabs(in_front(vec![front.clone(), back.clone()], 1));
    browser.press("phone");
    assert!(!browser.sent_input().is_empty());
    assert_eq!(shown(&browser), None);

    let both = vec![asking(front.clone()), back.clone()];
    browser.live.tabs(in_front(both, 1));
    browser.sent_input();
    browser.press("phone");
    assert!(browser.sent_input().is_empty());
    assert_eq!(shown(&browser).as_deref(), Some("question1"));
    let answer =
        |browser: &mut Browser, id: &str| browser.live.answer_dialog(id.to_owned(), true, None);
    assert!(!answer(&mut browser, "question2"));
    assert!(answer(&mut browser, "question1"));

    browser.live.tabs(in_front(vec![front, back], 2));
    assert_eq!(shown(&browser).as_deref(), Some("question2"));
}

#[tokio::test]
async fn a_context_paste_belongs_to_one_open_menu_on_one_tab_for_one_viewer() {
    let mut browser = browser();
    browser.show(&[1, 2], 1);
    let _phone = browser.watch("phone");
    let _other = browser.watch("other");
    let paste = |menu| json!({ "kind": "paste", "menu": menu, "text": "only here" });
    let menu = |browser: &Browser| browser.live.state.menu.as_ref().map(|menu| menu.id);
    browser.live.context_menu(1, "", None);
    let first = menu(&browser).unwrap();
    browser.show(&[1, 2], 2);
    browser.live.context_menu(1, "late", None);
    browser.say("phone", paste(first));
    assert_eq!(menu(&browser), None);
    browser.live.context_menu(2, "", None);
    let current = menu(&browser).unwrap();
    browser.say("phone", paste(first));
    browser.say("other", paste(current));
    browser.say("other", json!({ "kind": "choose", "menu": first }));
    assert!(browser.sent_input().is_empty());
    assert!(browser.live.in_control("phone"));
    browser.say("phone", paste(current));
    browser.say("phone", paste(current));
    let sent = browser.sent_input();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["method"], "Input.insertText");
    assert_eq!(sent[0]["sessionId"], "session2");
    assert_eq!(sent[0]["params"]["text"], "only here");
}

#[tokio::test]
async fn whoever_presses_takes_over_and_nothing_stays_held() {
    let mut browser = browser();
    browser.show(&[1], 1);
    let _phone = browser.watch("phone");
    let _tablet = browser.watch("tablet");
    browser.say("phone", shift("down"));
    browser.press("phone");
    let hover = json!({ "kind": "mouse", "action": "move", "x": 90, "y": 20 });
    browser.say("tablet", hover);
    let events = browser.sent_input();
    assert_eq!(events.len(), 2, "{events:?}");
    browser.press("tablet");
    for (viewer, input) in [
        ("phone", mouse("release")),
        ("phone", shift("up")),
        ("tablet", mouse("release")),
    ] {
        browser.say(viewer, input);
    }
    let events = browser.sent_input();
    let kinds: Vec<_> = events
        .iter()
        .map(|event| event["params"]["type"].as_str().unwrap_or("cancel"))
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
    assert_eq!(events[1]["params"]["buttons"], 0);
    // The old button ends outside of the page, so it clicks and drops nothing.
    assert!(events[2]["params"]["x"].as_f64().unwrap() < 0.);
    assert_eq!(events[5]["params"]["x"], 1.);
}

#[tokio::test]
async fn what_is_held_ends_once_on_the_page_where_it_began() {
    for end in ["leave", "replace", "switch", "select", "agent", "cancel"] {
        let mut browser = browser();
        browser.show(&[1, 2], 1);
        let _phone = browser.watch("phone");
        let _other = browser.watch("other");
        browser.say("phone", shift("down"));
        browser.press("phone");
        browser.say("other", json!({ "kind": "cancelInput" }));
        browser.live.driven(false);
        assert_eq!(browser.sent_input().len(), 2);
        match end {
            "leave" => browser.live.left("phone"),
            "replace" => drop(browser.watch("phone")),
            "switch" => browser.show(&[1, 2], 2),
            "select" => browser
                .live
                .input("phone", Input::Browser(Act::Tab { id: "2".into() })),
            "agent" => browser.live.driven(true),
            _ => browser.say("phone", json!({ "kind": "cancelInput" })),
        }
        let events = browser.sent_input();
        let kinds: Vec<_> = events
            .iter()
            .filter_map(|event| event["params"]["type"].as_str())
            .collect();
        assert_eq!(kinds, ["mouseMoved", "mouseReleased", "keyUp"], "{end}");
        assert!(events.iter().all(|event| event["sessionId"] == "session1"));
        assert!(browser.live.device.idle());
        if browser.live.seats.contains_key("phone") {
            browser.say("phone", shift("up"));
            assert!(browser.sent_input().is_empty(), "{end}");
        }
    }
}

#[tokio::test]
async fn a_viewer_reaches_only_the_tabs_of_this_window() {
    let mut browser = browser();
    browser.show(&[5], 5);
    browser.live.acted("phone");
    for id in ["8", "5"] {
        browser.live.act("phone", Act::Tab { id: id.into() });
        browser.live.act("phone", Act::CloseTab { id: id.into() });
    }
    let reached: Vec<_> = std::iter::from_fn(|| browser.commands.try_recv().ok())
        .filter_map(|said| match said {
            ToEngine::Activate { tab } | ToEngine::CloseTab { tab } => Some(tab),
            _ => None,
        })
        .collect();
    assert_eq!(reached, [5, 5]);
}

#[tokio::test]
async fn only_a_view_on_the_browsers_computer_learns_how_to_host_the_page() {
    let mut browser = browser();
    browser.show(&[5], 5);
    let mac = browser.join("mac", "ana", true);
    let phone = browser.join("phone", "ana", false);
    for viewer in ["mac", "phone"] {
        browser.look(viewer, true, None);
    }
    assert!(!browser.live.seats["phone"].hosts_layer());
    browser.live.show_layer(7, 1);
    assert_eq!(mac.newest().unwrap()["layer"], 7);
    let remote = phone.newest().unwrap();
    for secret in ["layer", "layerProcess", "layerRevision"] {
        assert!(remote.get(secret).is_none());
    }
}

#[tokio::test]
async fn an_action_allows_one_download() {
    let mut browser = browser();
    browser.show(&[1], 1);
    let phone = browser.watch("phone");
    let began = |browser: &mut Browser, id: &str| {
        browser.live.download_began(id.into(), "report.pdf".into());
    };
    browser.press("phone");
    began(&mut browser, "first");
    for action in ["move", "release"] {
        browser.say("phone", mouse(action));
        began(&mut browser, action);
    }
    for action in ["down", "up"] {
        browser.say("phone", shift(action));
        began(&mut browser, action);
    }
    let refused = browser.sent(|method| method == "Browser.cancelDownload");
    assert_eq!(refused.len(), 3);
    browser.live.delivered("first", None);
    browser.live.delivered("down", Some("report 2.pdf".into()));
    browser.live.publish();
    let saved = phone.newest().unwrap()["downloads"].clone();
    assert_eq!(
        saved,
        json!([{ "id": "down", "name": "report.pdf", "path": "report 2.pdf", "done": true }])
    );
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
    for name in ["report.pdf", "report 2.pdf"] {
        assert!(Path::new(&folder.path().join(name)).is_file());
    }
    assert_eq!(std::fs::read_to_string(one).unwrap(), "one");
    assert_eq!(std::fs::read_to_string(two).unwrap(), "two");
}

#[tokio::test]
async fn viewers_never_see_the_list_of_sites_without_a_blocker() {
    let saved = Arc::new(Mutex::new(Vec::<Privacy>::new()));
    let sink = Arc::clone(&saved);
    let own = Privacy {
        excluded_hosts: vec!["private.example".to_owned()],
        ..Privacy::default()
    };
    let save = move |privacy| sink.lock().unwrap().push(privacy);
    let mut browser = browser_with(Blocker::new(own, Some(Arc::new(save))));
    let viewer = browser.watch("ana");
    let mut tab = browser.tab(9);
    tab.address = "https://News.Example.com/story".to_owned();
    browser.live.tabs(in_front(vec![tab], 9));
    let state = viewer.newest().unwrap();
    assert!(!state.to_string().contains("private.example"));
    while browser.commands.try_recv().is_ok() {}

    let exclude = json!({ "kind": "adblock", "site": true, "enabled": false });
    browser.say("ana", exclude);
    let state = viewer.newest().unwrap();
    assert_eq!(state["adblock"], json!({ "enabled": true, "paused": true }));
    let excluded = ["news.example.com", "private.example"].map(str::to_owned);
    assert_eq!(saved.lock().unwrap()[0].excluded_hosts, excluded);
    let blocker = ToEngine::Adblock {
        enabled: true,
        excluded: excluded.to_vec(),
    };
    assert_eq!(browser.commands.try_recv().unwrap(), blocker);
    let reload = browser.commands.try_recv().unwrap();
    assert_eq!(reload, ToEngine::Reload { tab: 9 });
}
