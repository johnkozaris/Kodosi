use base64::Engine as _;
use futures_util::FutureExt as _;
use tokio::sync::mpsc;

use super::*;

const DAY: &str = "day:2026-11-28";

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
    runtime.dosi.turn_on(true).unwrap();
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
    let file = json!({"name":"studio.ink.svg","mime":"image/svg+xml","size":6,"data":"PHN2Zy8+"});
    assert_eq!(
        ask(&mut runtime, Some(item)).await,
        json!({"type":"artwork","to":"v","request":23,"file":file})
    );
    assert_eq!(
        ask(&mut runtime, sketch.to_str()).await["file"],
        Value::Null
    );
    std::fs::write(&sketch, "<svg>different revision</svg>").unwrap();
    show(&mut runtime, &sketch).await;
    assert_eq!(ask(&mut runtime, Some(item)).await["file"], Value::Null);

    let photo = root.path().join("photo.png");
    let grain = |x: u32, y: u32| (x / 8 + (x * 7919 + y * 104_729) % 7) as u8;
    let picture = image::RgbImage::from_fn(1600, 1200, |x, y| image::Rgb([grain(x, y); 3]));
    picture.save(&photo).unwrap();
    show(&mut runtime, &photo).await;
    let gallery = ask(&mut runtime, None).await;
    let items = gallery["items"].as_array().unwrap();
    let item = items.iter().find(|item| item["name"] == "photo.png");
    let item = item.unwrap()["id"].as_str().unwrap();
    let mut file = ask(&mut runtime, Some(item)).await["file"].take();
    let copy = crate::pipe::BASE64.decode(file["data"].take().as_str().unwrap());
    let copy = copy.unwrap();
    assert!(copy.len() <= ::notes::MOST_FILE_BYTES, "it fits a note");
    let copy = image::load_from_memory(&copy).unwrap();
    let bent = (copy.width() * 3).abs_diff(copy.height() * 4);
    assert!(bent < 4, "it keeps its shape, to the pixel");
    let named = json!({"name":"photo.jpg","mime":"image/jpeg","size":file["size"],"data":null});
    assert_eq!(file, named);
    runtime.here.dosi_canvas.stop().await;
    runtime.notes.shutdown().await;
}

/// A page with questions for an agent on another computer.
struct Asking {
    runtime: Runtime,
    remote: crate::network::RemoteSession,
    requests: mpsc::Receiver<crate::network::TestRemoteRequest>,
    _open: (Subscription, mpsc::Sender<crate::network::RemoteUpdate>),
    root: tempfile::TempDir,
}

/// The chat of the agent, over one connection.
struct AgentChat(mpsc::Sender<Vec<u8>>);

impl AgentChat {
    async fn says(&self, frame: Value) {
        drop(self.0.send(serde_json::to_vec(&frame).unwrap()).await);
    }

    async fn shows(&self, conversation: &str) {
        let facts = json!({"agent":"copilot"});
        self.says(json!({"snapshot":{"destination":conversation,"revision":0,"state":"idle","facts":facts,"items":[]}}))
            .await;
    }
}

impl Asking {
    async fn new() -> Self {
        let (mut runtime, root) = registry_fixture();
        sign_in(&mut runtime, true);
        runtime.notes_account();
        let remote = my_terminal("studio");
        let (view, requests, updates) = open_view(&mut runtime, &remote).await;
        let mut asking = Self {
            runtime,
            remote,
            requests,
            _open: (view, updates),
            root,
        };
        asking.chats();
        asking.page(json!({"type":"open"})).await;
        asking
    }

    /// The session is there with the chat of its agent, so a page can ask it.
    fn chats(&mut self) {
        let remote = self.runtime.remotes.get_mut(self.remote.id).unwrap();
        remote.record.program = Some("copilot".to_owned());
        remote.record.face = Some(crate::agents::SessionFace::Chat);
        self.runtime.publish_catalog();
    }

    async fn connects_again(&mut self) {
        let (view, requests, updates) = open_view(&mut self.runtime, &self.remote).await;
        (self.requests, self._open) = (requests, (view, updates));
        self.chats();
        self.runtime.tend_asks();
    }

    /// The app ends and starts again, and has no connection yet.
    async fn starts_again(&mut self) {
        self.runtime.stop(false).await;
        self.runtime = runtime_in(self.root.path());
        sign_in(&mut self.runtime, true);
        self.runtime.notes_account();
        self.runtime.tend_asks();
    }

    async fn signs_in(&mut self, user: Uuid) {
        self.runtime
            .network
            .assume_identity(crate::network::Identity {
                user_id: user.to_string(),
                device_id: "this-device".to_owned(),
                display_name: "You".to_owned(),
                enrolled: true,
            });
        self.runtime.synchronize_account().unwrap();
        self.page(json!({"type":"open"})).await;
    }

    /// The page says something, and the runtime hears it.
    async fn page(&mut self, mut message: Value) {
        (message["view"], message["today"]) = (json!("v"), json!("2026-11-28"));
        let notebook = self.runtime.notes.state().unwrap();
        self.runtime.notes_send(notebook, &message.to_string());
        loop {
            let said = timeout(Duration::from_secs(20), self.runtime.notes.said()).await;
            let answer = said.unwrap();
            let heard = answer.outside.is_some();
            self.runtime.notes_answer(answer);
            if heard {
                return self.runtime.tend_asks();
            }
        }
    }

    fn target(&self) -> String {
        format!("{}:{}:copilot", self.remote.id, self.remote.incarnation_id)
    }

    async fn ask(&mut self, id: &str) {
        self.ask_from(DAY, id).await;
    }

    async fn ask_from(&mut self, leaf: &str, id: &str) {
        let target = self.target();
        self.page(
            json!({"type":"ask","id":id,"leaf":leaf,"target":target,"text":"What is this?",
            "note":"Whales","words":"It is as long as a bus.\n\nIt sings.","sketch":false,"pictures":[]}),
        )
        .await;
    }

    async fn ask_again(&mut self, id: &str) {
        let target = self.target();
        self.page(json!({"type":"askAgain","id":id,"target":target}))
            .await;
    }

    /// What a page that opens now hears of the questions.
    async fn told(&mut self) -> Value {
        self.opened().await.1
    }

    /// What stands on the day of the questions.
    async fn text(&mut self) -> Value {
        self.opened().await.0["leaves"][0]["body"]["text"].clone()
    }

    /// The notebook and the questions, as a page that opens now has them.
    async fn opened(&mut self) -> (Value, Value) {
        let notebook = self.runtime.notes.state().unwrap();
        let open = json!({"type":"open","view":"v","today":"2026-11-28"});
        self.runtime.notes_send(notebook, &open.to_string());
        let mut book = Value::Null;
        loop {
            let said = timeout(Duration::from_secs(20), self.runtime.notes.said()).await;
            let mut said = said.unwrap();
            for frame in said.frames.drain(..) {
                let mut frame = serde_json::from_str::<Value>(&frame).unwrap();
                match frame["type"].as_str() {
                    Some("book") => book = frame,
                    Some("asks") if !book.is_null() => return (book, frame["asks"].take()),
                    _ => {}
                }
            }
            self.runtime.notes_answer(said);
        }
    }

    async fn state(&mut self) -> Value {
        self.told().await[0]["state"].clone()
    }

    /// The connection to the chat that a question opens next.
    async fn chat(&mut self) -> AgentChat {
        AgentChat(meanwhile(&mut self.runtime, pipe_opened(&mut self.requests)).await)
    }

    /// What the chat hears next.
    async fn heard(&mut self) -> Value {
        let message = meanwhile(&mut self.runtime, pipe_message(&mut self.requests)).await;
        serde_json::from_slice(&message).unwrap()
    }

    /// Whatever runs for the questions ends.
    async fn settle(&mut self) {
        while self.runtime.jobs.len() > 0 {
            complete_next_job(&mut self.runtime).await;
        }
        self.runtime.tend_asks();
    }

    async fn after(&mut self, seconds: u64) {
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(seconds)).await;
        tokio::task::yield_now().await;
        tokio::time::resume();
        self.runtime.tend_asks();
    }
}

/// The questions go on until this is there.
async fn meanwhile<T>(runtime: &mut Runtime, there: impl Future<Output = T>) -> T {
    let going = async {
        loop {
            complete_next_job(runtime).await;
            runtime.tend_asks();
        }
    };
    tokio::select! {
        there = there => there,
        () = going => unreachable!(),
    }
}

#[tokio::test]
async fn a_question_reaches_its_conversation_once_and_the_answer_comes_over_a_later_connection() {
    let mut asking = Asking::new().await;
    asking.ask("whale").await;
    let chat = asking.chat().await;
    chat.shows("first").await;
    let sent = asking.heard().await;
    let words = ["do", "destination", "promptFor", "text", "waits"].map(|part| &sent[part]);
    let asked = "What is this?\n\n\
        [Kodosi] From the note \"Whales\". Your last message lands on that note, so let it be the answer itself, \
        short and plain.\nIt is as long as a bus.\n\nIt sings.";
    let expected = json!(["send", "first", "copilot", asked, true]);
    assert_eq!(json!(words), expected);

    // Nobody knows whether they arrived, and the person began another conversation.
    drop(chat);
    asking.settle().await;
    asking.after(1).await;
    let chat = asking.chat().await;
    chat.shows("second").await;
    assert_eq!(asking.heard().await, sent);
    chat.says(json!({"sent":{"id":sent["id"]}})).await;
    let waits = json!({"do":"awaitAnswer","id":sent["id"]});
    assert_eq!(asking.heard().await, waits);

    // This connection held, so the next one comes at once.
    asking.after(60).await;
    drop(chat);
    asking.settle().await;
    let chat = asking.chat().await;
    assert_eq!(asking.heard().await, waits, "the words do not go out again");
    chat.says(json!({"answered":{"id":sent["id"],"text":"A whale."}}))
        .await;
    asking.settle().await;
    assert_eq!(asking.told().await, json!([]));
    assert_eq!(asking.text().await, "> A whale.\n");
    asking.runtime.notes.shutdown().await;
}

/// A phone ends an app that nobody looks at, and the agent works on meanwhile.
#[tokio::test]
async fn an_answer_comes_in_a_later_run_of_the_app_and_the_words_do_not_go_out_again() {
    let mut asking = Asking::new().await;
    asking.ask("whale").await;
    let chat = asking.chat().await;
    chat.shows("first").await;
    let sent = asking.heard().await;
    chat.says(json!({"sent":{"id":sent["id"]}})).await;
    let waits = asking.heard().await;

    asking.starts_again().await;
    asking.after(60).await;
    assert_eq!(asking.state().await, "working", "it has no connection yet");
    asking.connects_again().await;
    let chat = asking.chat().await;
    assert_eq!(asking.heard().await, waits, "the agent has the words");
    chat.says(json!({"answered":{"id":sent["id"],"text":"A whale."}}))
        .await;
    asking.settle().await;
    assert_eq!(asking.text().await, "> A whale.\n");
    asking.starts_again().await;
    assert_eq!(asking.told().await, json!([]), "it is over");
    asking.runtime.notes.shutdown().await;
}

/// The app ended before the chat said whether it has the words, and the person began another conversation there.
#[tokio::test]
async fn words_that_may_have_arrived_go_out_again_only_when_the_person_says_so_and_nowhere_else() {
    let mut asking = Asking::new().await;
    asking.ask("whale").await;
    let chat = asking.chat().await;
    chat.shows("first").await;
    let sent = asking.heard().await;

    asking.starts_again().await;
    asking.connects_again().await;
    asking.settle().await;
    assert_eq!(asking.runtime.jobs.len(), 0, "nothing goes out by itself");
    assert_eq!(asking.state().await, "failed");
    asking.ask_again("whale").await;
    let chat = asking.chat().await;
    chat.shows("second").await;
    assert_eq!(asking.heard().await, sent);
    asking.runtime.notes.shutdown().await;
}

#[tokio::test]
async fn an_account_sees_no_question_of_another_one() {
    let mut asking = Asking::new().await;
    let (ana, ben) = (Uuid::now_v7(), Uuid::now_v7());
    asking.signs_in(ana).await;
    asking.ask("whale").await;
    let asked = asking.told().await;
    assert_eq!(asked[0]["id"], "whale");
    asking.signs_in(ben).await;
    assert_eq!(asking.told().await, json!([]));
    asking.signs_in(ana).await;
    assert_eq!(asking.told().await, asked);
    asking.starts_again().await;
    assert_eq!(asking.told().await, asked);
    asking.runtime.notes.shutdown().await;
}

/// The note was removed while the agent worked.
#[tokio::test]
async fn an_answer_without_a_note_stays_in_the_chat() {
    let mut asking = Asking::new().await;
    asking.ask_from("page:gone", "whale").await;
    let chat = asking.chat().await;
    chat.shows("first").await;
    let sent = asking.heard().await;
    chat.says(json!({"sent":{"id":sent["id"]}})).await;
    asking.heard().await;
    chat.says(json!({"answered":{"id":sent["id"],"text":"A whale."}}))
        .await;
    asking.settle().await;
    let session = asking.remote.id.to_string();
    let why = "Remote answered, but the note is gone.";
    assert_eq!(
        asking.told().await,
        json!([{"id":"whale","leaf":"page:gone","session":session,"name":"Remote","state":"inChat","why":why}])
    );
    asking.page(json!({"type":"askDone","id":"whale"})).await;
    assert_eq!(asking.told().await, json!([]));
    asking.runtime.notes.shutdown().await;
}

#[tokio::test]
async fn words_that_missed_their_half_minute_never_go_out() {
    let mut asking = Asking::new().await;
    asking.ask("whale").await;
    let chat = asking.chat().await;
    asking.after(28).await;
    drop(chat);
    asking.settle().await;
    asking.after(1).await;
    let chat = asking.chat().await;
    asking.after(2).await;
    chat.shows("first").await;
    asking.settle().await;
    while let Ok(request) = asking.requests.try_recv() {
        let words = matches!(request, crate::network::TestRemoteRequest::PipeData { .. });
        assert!(!words, "the agent was there a second too late");
    }
    assert_eq!(asking.state().await, "failed");
    for _ in 0..2 {
        asking.ask_again("whale").await;
    }
    assert_eq!(asking.runtime.jobs.len(), 1, "two presses ask once");
    asking.runtime.notes.shutdown().await;
}

#[tokio::test]
async fn at_most_sixteen_questions_go_on_however_they_were_asked() {
    let mut asking = Asking::new().await;
    for at in 0..17 {
        asking.ask(&at.to_string()).await;
    }
    asking.ask_again("16").await;
    let told = asking.told().await;
    let states = told.as_array().unwrap().iter().map(|ask| &ask["state"]);
    assert_eq!(states.filter(|state| *state == "working").count(), 16);
    asking.runtime.notes.shutdown().await;
}

/// Its chat comes in the moment in which the person puts the question away.
#[tokio::test]
async fn words_that_the_person_took_back_first_do_not_go_out() {
    let mut asking = Asking::new().await;
    asking.ask("whale").await;
    let chat = asking.chat().await;
    chat.shows("first").await;
    asking.page(json!({"type":"askDone","id":"whale"})).await;
    asking.settle().await;
    asking.after(30).await;
    asking.settle().await;
    while let Ok(request) = asking.requests.try_recv() {
        let words = matches!(request, crate::network::TestRemoteRequest::PipeData { .. });
        assert!(!words, "the chat hears nothing of it");
    }
    assert_eq!(asking.runtime.asks.due(), None);
    asking.runtime.notes.shutdown().await;
}

#[tokio::test]
async fn words_that_were_taken_back_without_a_connection_come_back_with_the_next_one() {
    let mut asking = Asking::new().await;
    asking.ask("whale").await;
    let chat = asking.chat().await;
    chat.shows("first").await;
    let sent = asking.heard().await;
    asking.page(json!({"type":"askDone","id":"whale"})).await;
    assert_eq!(asking.told().await, json!([]));
    drop(asking.chat().await);
    asking.settle().await;
    asking.after(1).await;
    let chat = asking.chat().await;
    let back = json!({"do":"letGo","id":sent["id"]});
    assert_eq!(asking.heard().await, back);
    chat.says(json!({"answered":{"id":sent["id"],"text":"","failure":"No answer."}}))
        .await;
    asking.settle().await;
    assert_eq!(asking.runtime.asks.due(), None);
    asking.runtime.notes.shutdown().await;
}

#[tokio::test]
async fn a_sign_in_that_ends_does_not_end_a_question_and_its_words_go_out_once() {
    let mut asking = Asking::new().await;
    asking.ask("whale").await;
    let chat = asking.chat().await;
    chat.shows("first").await;
    let sent = asking.heard().await;
    chat.says(json!({"sent":{"id":sent["id"]}})).await;
    let waits = asking.heard().await;

    asking.runtime.network.assume_ended().await;
    asking.runtime.synchronize_account().unwrap();
    asking.after(29).await;
    assert_eq!(asking.state().await, "working");
    asking.after(1).await;
    assert_eq!(asking.state().await, "failed");
    asking.ask_again("whale").await;
    assert_eq!(asking.state().await, "working", "its agent can come back");

    sign_in(&mut asking.runtime, true);
    asking.connects_again().await;
    let _chat = asking.chat().await;
    assert_eq!(asking.heard().await, waits);
    asking.runtime.notes.shutdown().await;
}

#[tokio::test]
async fn an_agent_that_began_anew_gets_a_question_only_when_the_person_sends_it_on() {
    let mut asking = Asking::new().await;
    asking.ask("whale").await;
    let before = asking.chat().await;
    before.shows("first").await;
    let sent = asking.heard().await;

    asking.remote.incarnation_id = Uuid::now_v7();
    asking.connects_again().await;
    drop(before);
    asking.settle().await;
    asking.after(30).await;
    assert_eq!(asking.state().await, "failed");
    asking.ask_again("whale").await;
    let chat = asking.chat().await;
    chat.shows("first").await;
    let again = asking.heard().await;
    assert_eq!(again["text"], sent["text"]);
    assert_ne!(again["id"], sent["id"]);
    asking.runtime.notes.shutdown().await;
}

/// Its drawing goes to Dosi's computer first, and the person can begin anew with Dosi meanwhile.
#[tokio::test]
async fn a_question_with_a_drawing_goes_into_the_conversation_that_dosi_has_by_then() {
    let mut asking = Asking::new().await;
    asking.runtime.dosi.turn_on(true).unwrap();
    asking.runtime.keep_dosi_canvas();
    asking.runtime.tell_dosi_status(true);
    asking.runtime.dosi.renew().unwrap();
    let ink = crate::pipe::BASE64.encode(crate::files::picture_fixtures::SCREENSHOT);
    asking
        .page(
            json!({"type":"ask","id":"whale","leaf":DAY,"target":"dosi","text":"What is this?",
        "note":"Whales","words":"It sings.","sketch":true,"pictures":[ink]}),
        )
        .await;
    assert_eq!(asking.state().await, "working");
    asking.runtime.dosi.renew().unwrap();
    asking.settle().await;
    assert_eq!(asking.state().await, "working");
    let dosi = json!(asking.runtime.dosi.snapshot());
    let question = &dosi["queued"][0];
    let shown = ["text", "fromNote"].map(|part| &question[part]);
    let note = json!({"name":"Whales","text":"It sings."});
    assert_eq!(json!(shown), json!(["What is this?", note]), "{dosi}");
    assert_eq!(dosi.to_string().matches("What is this?").count(), 1);
    asking.runtime.here.dosi_canvas.stop().await;
    asking.runtime.notes.shutdown().await;
}

/// The log that Dosi's devices share has room for 24 KB in a message.
#[tokio::test]
async fn dosi_gets_all_of_a_long_note_as_a_file_and_its_views_beside_it_with_the_name_of_the_note()
{
    let mut asking = Asking::new().await;
    asking.runtime.dosi.turn_on(true).unwrap();
    asking.runtime.keep_dosi_canvas();
    asking.runtime.tell_dosi_status(true);
    asking.runtime.dosi.renew().unwrap();
    let ink = crate::pipe::BASE64.encode(crate::files::picture_fixtures::SCREENSHOT);
    let words = "It sings, and it is as long as a bus.\n".repeat(1000);
    asking
        .page(
            json!({"type":"ask","id":"whale","leaf":DAY,"target":"dosi","text":"What is this?",
            "note":"Whales: what?","words":words,"sketch":false,"pictures":[ink, ink]}),
        )
        .await;
    asking.settle().await;
    let dosi = json!(asking.runtime.dosi.snapshot());
    let question = &dosi["queued"][0];
    let shown = ["text", "fromNote"].map(|part| &question[part]);
    let note = json!({"name":"Whales: what?"});
    assert_eq!(json!(shown), json!(["What is this?", note]), "{dosi}");
    let [first, second, rest] = [0, 1, 2].map(|at| &question["attachments"][at]);
    assert_eq!(
        json!([first["name"], second["name"], rest["name"]]),
        json!(["Whales what.png", "Whales what 2.png", "Whales what.md"])
    );
    let folder = asking.runtime.dosi.input_folder();
    let file = folder
        .join(rest["sha256"].as_str().unwrap())
        .join("Whales what.md");
    assert_eq!(std::fs::read_to_string(file).unwrap(), words);
    asking.runtime.here.dosi_canvas.stop().await;
    asking.runtime.notes.shutdown().await;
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
