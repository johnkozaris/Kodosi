use base64::Engine as _;
use futures_util::FutureExt as _;
use tokio::sync::mpsc;

use super::*;

async fn notes_frames(runtime: &mut Runtime) -> Vec<Value> {
    timeout(Duration::from_secs(20), runtime.notes.said())
        .await
        .unwrap()
        .frames
        .iter()
        .map(|frame| serde_json::from_str(frame).unwrap())
        .collect()
}

fn notes_send(notebook: u64, message: &Value) -> Command {
    Command::NotesSend {
        request_id: Uuid::now_v7().to_string(),
        notebook,
        frame: message.to_string(),
    }
}

#[tokio::test]
async fn notes_can_only_pick_a_current_picture_from_the_owners_canvas() {
    let (mut runtime, root) = registry_fixture();
    runtime.notes_account();
    let notebook = runtime.notes.state().unwrap();
    runtime.notes_send(
        notebook,
        r#"{"type":"open","view":"v","today":"2026-11-28"}"#,
    );
    assert_eq!(notes_frames(&mut runtime).await[0]["type"], "book");
    runtime.keep_dosi_canvas();
    let sketch = root.path().join("studio.ink.svg");
    std::fs::write(&sketch, "<svg/>").unwrap();
    let show = async |runtime: &mut Runtime, path: &Path| {
        let id = runtime.here.dosi_canvas.id().unwrap();
        let canvas = runtime.here.dosi_canvas.canvas().unwrap();
        canvas
            .show(crate::canvas::Show {
                paths: vec![path.to_owned()],
                address: None,
                browser_as_it_is: false,
                screen: None,
                folder: root.path().to_owned(),
                session: id.to_string(),
                agent: None,
            })
            .await
            .unwrap();
        runtime.sync_dosi_canvas(id);
    };
    show(&mut runtime, &sketch).await;

    let ask = async |runtime: &mut Runtime, id: Option<&str>| {
        let message = json!({"type":"artwork","view":"v","request":23,"id":id});
        runtime.notes_send(notebook, &message.to_string());
        let answer = timeout(Duration::from_secs(5), runtime.notes.said())
            .await
            .unwrap();
        runtime.notes_answer(answer);
        if runtime.jobs.len() > 0 {
            complete_next_job(runtime).await;
        }
        let frames = notes_frames(runtime).await;
        if frames[0]["type"] != "part" {
            return frames[0].clone();
        }
        let parts = frames.iter().map(|frame| frame["part"].as_str().unwrap());
        serde_json::from_str(&parts.collect::<String>()).unwrap()
    };
    let gallery = ask(&mut runtime, None).await;
    assert_eq!(gallery["items"][0]["name"], "studio.ink.svg", "{gallery}");
    assert!(!gallery.to_string().contains(root.path().to_str().unwrap()));
    let item = gallery["items"][0]["id"].as_str().unwrap();
    assert_eq!(
        ask(&mut runtime, Some(item)).await,
        json!({"type":"artwork","to":"v","request":23,"data":"PHN2Zy8+"})
    );
    assert_eq!(
        ask(&mut runtime, sketch.to_str()).await["data"],
        Value::Null
    );
    std::fs::write(&sketch, "<svg>different revision</svg>").unwrap();
    show(&mut runtime, &sketch).await;
    assert_eq!(ask(&mut runtime, Some(item)).await["data"], Value::Null);

    let photo = root.path().join("photo.png");
    let bytes = (0..2_000_000u32).map(|at| at as u8).collect::<Vec<_>>();
    std::fs::write(&photo, &bytes).unwrap();
    show(&mut runtime, &photo).await;
    let gallery = ask(&mut runtime, None).await;
    let items = gallery["items"].as_array().unwrap();
    let item = items.iter().find(|item| item["name"] == "photo.png");
    let item = item.unwrap()["id"].as_str().unwrap();
    assert!(
        ask(&mut runtime, Some(item)).await["data"] == *crate::pipe::BASE64.encode(&bytes),
        "a large picture arrives whole"
    );
    runtime.here.dosi_canvas.stop().await;
    runtime.notes.shutdown().await;
}

#[tokio::test]
async fn a_question_from_a_note_reaches_its_agent_once_and_the_answer_comes_after_a_lost_connection()
 {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, true);
    runtime.notes_account();
    let notebook = runtime.notes.state().unwrap();
    let remote = my_terminal("studio");
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let record = &mut runtime.remotes.get_mut(remote.id).unwrap().record;
    record.program = Some("copilot".to_owned());
    record.face = Some(crate::agents::SessionFace::Chat);
    runtime.publish_catalog();
    let tell = |runtime: &Runtime, message: Value| {
        runtime.notes_send(notebook, &message.to_string());
    };
    let hear = async |runtime: &mut Runtime, kind: &str| loop {
        let said = timeout(Duration::from_secs(20), runtime.notes.said()).await;
        let answer = said.unwrap();
        let first = answer.frames.iter().find_map(|frame| {
            let frame: Value = serde_json::from_str(frame).unwrap();
            let first = frame[kind].get(0).cloned();
            first.filter(|_| frame["type"] == kind)
        });
        runtime.notes_answer(answer);
        if let Some(first) = first {
            break first;
        }
    };
    let open = json!({"type":"open","view":"v","today":"2026-11-28"});
    tell(&runtime, open.clone());
    let target = hear(&mut runtime, "targets").await;
    assert_eq!(target["session"], remote.id.to_string());

    let ask = |id: &str, target: &str| json!({"type":"ask","view":"v","id":id,"leaf":"page:ideas","target":target,"text":"What is this?","waits":true});
    let elsewhere = format!("{}:{}:copilot", remote.id, Uuid::now_v7());
    tell(&runtime, ask("other", &elsewhere));
    assert_eq!(
        hear(&mut runtime, "asks").await["state"],
        "failed",
        "another run gets nothing"
    );
    tell(&runtime, json!({"type":"askDone","id":"other"}));

    tell(&runtime, ask("whale", target["id"].as_str().unwrap()));
    assert_eq!(hear(&mut runtime, "asks").await["state"], "working");
    runtime.tend_asks();
    let frames = pipe_opened(&mut requests).await;
    let chat = Uuid::now_v7().to_string();
    let linked = json!({"snapshot":{"destination":chat,"revision":0,"state":"idle","facts":{"agent":"copilot"},"items":[]}});
    let say = async |frames: &mpsc::Sender<Vec<u8>>, frame: &Value| {
        frames
            .send(serde_json::to_vec(frame).unwrap())
            .await
            .unwrap();
    };
    let told = async |requests: &mut mpsc::Receiver<_>| -> Value {
        serde_json::from_slice(&pipe_message(requests).await).unwrap()
    };
    say(&frames, &linked).await;
    let sent = told(&mut requests).await;
    assert_eq!(
        (&sent["do"], &sent["promptFor"], &sent["text"]),
        (&json!("send"), &json!("copilot"), &json!("What is this?"))
    );
    say(&frames, &json!({"sent":{"id":sent["id"]}})).await;
    let waits = json!({"do":"awaitAnswer","id":sent["id"]});
    assert_eq!(told(&mut requests).await, waits);

    drop(frames);
    while runtime.jobs.len() > 0 {
        complete_next_job(&mut runtime).await;
    }
    tokio::time::sleep_until(runtime.asks.due().unwrap()).await;
    runtime.tend_asks();
    let frames = pipe_opened(&mut requests).await;
    say(&frames, &linked).await;
    assert_eq!(
        told(&mut requests).await,
        waits,
        "the words do not go out again"
    );
    say(
        &frames,
        &json!({"answered":{"id":sent["id"],"text":"A whale."}}),
    )
    .await;
    while runtime.jobs.len() > 0 {
        complete_next_job(&mut runtime).await;
    }
    tell(&runtime, open);
    let answer = loop {
        let ask = hear(&mut runtime, "asks").await;
        if ask["state"] != "working" {
            break ask;
        }
    };
    assert_eq!(
        answer,
        json!({"id":"whale","leaf":"page:ideas","session":remote.id.to_string(),"name":"Remote","state":"answered","text":"A whale."}),
        "a page that opens later gets the answer too"
    );
    runtime.notes.shutdown().await;
}

/// A phone has no session open while its notes show.
#[tokio::test]
async fn an_agent_can_be_asked_while_nobody_has_its_session_open() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, true);
    let runs = |program: &str| {
        let status = json!({"state":"idle","program":program});
        serde_json::from_value::<crate::network::TerminalStatus>(status).unwrap()
    };
    let mut remote = my_terminal("studio");
    remote.status = Some(runs("copilot"));
    runtime.replace_remotes(vec![remote.clone()]);
    runtime.refresh_details();
    let detail = json!({"sessionId":remote.id.to_string(),"program":"copilot","face":"chat"});
    let details = crate::protocol::Reply::Details {
        details_version: 1,
        details: Some(vec![serde_json::from_value(detail).unwrap()]),
    };
    runtime.details_answered("studio", Ok(Some(details)));
    let chats = |runtime: &Runtime| {
        let entry = runtime.listing(runtime.entries()).sessions.remove(0);
        entry.face.is_some() && entry.shown_face == crate::agents::SessionFace::Chat
    };
    assert!(chats(&runtime));

    // What the computer told was about another program.
    let mut later = remote.clone();
    later.status = Some(runs("claude"));
    runtime.replace_remotes(vec![later]);
    assert!(!chats(&runtime));
}

#[tokio::test]
async fn a_question_that_cannot_go_out_ends_and_never_goes_out_later() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, true);
    runtime.notes_account();
    let notebook = runtime.notes.state().unwrap();
    let remote = my_terminal("studio");
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let record = &mut runtime.remotes.get_mut(remote.id).unwrap().record;
    record.program = Some("copilot".to_owned());
    record.face = Some(crate::agents::SessionFace::Chat);
    runtime.publish_catalog();
    let target = format!("{}:{}:copilot", remote.id, remote.incarnation_id);
    let open = json!({"type":"open","view":"v","today":"2026-11-28"});
    runtime.notes_send(notebook, &open.to_string());
    let shows = async |runtime: &mut Runtime, wanted: &str| {
        let mut shown = false;
        while !shown {
            let said = timeout(Duration::from_secs(20), runtime.notes.said()).await;
            let answer = said.expect(wanted);
            shown = answer.frames.iter().any(|frame| {
                let frame: Value = serde_json::from_str(frame).unwrap();
                let ask = frame["asks"].get(0);
                ask.is_some_and(|ask| ask["state"] == wanted)
            });
            runtime.notes_answer(answer);
        }
    };
    let ask = json!({"type":"ask","view":"v","id":"whale","leaf":"page:ideas","target":target,"text":"What is this?","waits":true});
    let ask = serde_json::from_value(ask).unwrap();
    runtime.notes_answer(::notes::Answer {
        outside: Some(::notes::Outside::Ask(ask)),
        ..::notes::Answer::default()
    });

    // The computer went just now. Each connection breaks before the words are out.
    let mut tries = 0;
    loop {
        let running = runtime.jobs.len();
        runtime.tend_asks();
        if runtime.jobs.len() == running {
            break;
        }
        drop(pipe_opened(&mut requests).await);
        let due = loop {
            complete_next_job(&mut runtime).await;
            if let Some(due) = runtime.asks.due() {
                break due;
            }
        };
        tries += 1;
        assert!(tries < 20, "it has an end");
        tokio::time::pause();
        tokio::time::sleep_until(due).await;
        tokio::time::resume();
    }
    assert!(tries > 1, "it tried again by itself");
    shows(&mut runtime, "failed").await;
    runtime.tend_asks();
    assert_eq!(runtime.jobs.len(), 0, "nothing goes out later");

    for _ in 0..2 {
        runtime.notes_answer(::notes::Answer {
            outside: Some(::notes::Outside::AskAgain {
                id: "whale".to_owned(),
                target: target.clone(),
            }),
            ..::notes::Answer::default()
        });
        runtime.tend_asks();
    }
    assert_eq!(runtime.jobs.len(), 1, "two presses ask once");
    shows(&mut runtime, "working").await;

    // Nobody waits for ever after a new sign-in.
    runtime.network.assume_nobody();
    runtime.synchronize_account().unwrap();
    runtime.tend_asks();
    shows(&mut runtime, "failed").await;
    runtime.notes.shutdown().await;
}

#[tokio::test]
async fn the_notebook_of_a_computer_is_open_whatever_the_sign_in_does_and_each_account_has_its_own()
{
    let (mut runtime, _root) = registry_fixture();
    let mut events = runtime.clients.listen();
    let send = |runtime: &mut Runtime, envelope: CommandEnvelope| {
        runtime.command(&envelope, Client::new(Origin::App));
    };
    let said = |runtime: &Runtime, message: &Value| {
        as_client(runtime, notes_send(runtime.notes.state().unwrap(), message))
    };
    let mut named = move || loop {
        if let crate::EventBody::NotesState { notebook } = events.try_recv().unwrap().event {
            return notebook;
        }
    };
    let sign_in = |runtime: &mut Runtime, user: Uuid| {
        runtime.network.assume_identity(crate::network::Identity {
            user_id: user.to_string(),
            device_id: "this-device".to_owned(),
            display_name: "You".to_owned(),
            enrolled: true,
        });
        runtime.synchronize_account().unwrap();
    };
    let open = json!({"type": "open", "view": "view", "today": "2026-11-28"});
    runtime.notes_account();
    assert_eq!(named(), runtime.notes.state());
    let before_sign_in = said(&runtime, &open);
    send(&mut runtime, before_sign_in.clone());
    let book = &notes_frames(&mut runtime).await[0];
    let write = json!({"type": "edit", "view": "view", "leaf": "day:2026-11-28", "seq": 1, "epoch": book["epoch"], "base": 1,
        "change": {"text": {"at": 0, "remove": 0, "insert": "Finish the total"}}});
    assert_eq!(
        (&book["leaves"], &book["reach"]),
        (&json!([]), &json!("here"))
    );
    let edit = said(&runtime, &write);
    send(&mut runtime, edit);
    assert_eq!(notes_frames(&mut runtime).await[0]["type"], "saved");

    let (ana, ben) = (Uuid::now_v7(), Uuid::now_v7());
    sign_in(&mut runtime, ana);
    assert_eq!(named(), runtime.notes.state());
    send(&mut runtime, before_sign_in);
    assert!(
        runtime.notes.said().now_or_never().is_none(),
        "a page of the notebook that was open before writes in no other"
    );
    let mut from_before = said(&runtime, &open);
    from_before.account_epoch -= 1;
    send(&mut runtime, from_before);
    assert_eq!(
        notes_frames(&mut runtime).await[0]["leaves"][0]["body"]["text"],
        "Finish the total",
        "the account got the notes of the computer, and a page saves while the sign-in changes"
    );

    sign_in(&mut runtime, ben);
    assert_eq!(named(), runtime.notes.state());
    let opened = said(&runtime, &open);
    send(&mut runtime, opened);
    assert_eq!(notes_frames(&mut runtime).await[0]["leaves"], json!([]));

    sign_in(&mut runtime, ana);
    assert_eq!(named(), runtime.notes.state());
    let of_ana = runtime.notes.state();
    runtime.network.assume_nobody();
    runtime.synchronize_account().unwrap();
    assert_eq!(runtime.notes.state(), of_ana);
    let opened = said(&runtime, &open);
    send(&mut runtime, opened);
    let book = &notes_frames(&mut runtime).await[0];
    assert_eq!(
        book["leaves"][0]["body"]["text"], "Finish the total",
        "the notebook stays after sign-out"
    );
}
