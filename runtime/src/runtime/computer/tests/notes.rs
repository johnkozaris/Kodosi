use base64::Engine as _;
use futures_util::FutureExt as _;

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
