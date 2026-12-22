use super::*;
use crate::chat::relay;

proptest::proptest! {
    #[test]
    fn every_relay_is_one_visible_line_even_if_names_and_messages_are_not(
        value in "[a-zΑ-Ω一-丑\\p{Cc}\\p{Cf}\\p{Zl}\\p{Zp}]{1,100}",
    ) {
        use relay::{Mention, Place, Sender};
        let sender = Sender::Agent {
            agent: value.clone(),
            person: value.clone(),
            terminal: Some(Place { id: Uuid::now_v7(), name: value.clone(), folder: Some(value.clone()) }),
        };
        let text = format!("start{value}finish");
        let mention = Mention {
            author: "ana".into(), project: value.clone(), project_id: Uuid::nil(), from: sender.clone(),
            text: text.clone(), position: 1,
        };
        for line in [
            relay::message_line(&sender, &text),
            relay::mention_line(&[mention]).unwrap(),
        ] {
            assert!(!line.chars().any(crate::links::is_hidden));
            assert!(line.contains("start") && line.contains("finish"));
        }
    }

    #[test]
    fn stale_project_pages_and_deleted_posts_never_replay_mentions(
        pages in proptest::collection::vec((0..2usize, 0..12_u64, proptest::bool::ANY), 1..32),
    ) {
        let mut mentions = messages::Mentions::default();
        let projects = [Uuid::now_v7(), Uuid::now_v7()];
        let mut delivered = std::collections::HashSet::new();
        for project in projects {
            assert!(mentions.observe(project, &json!({"messages":[]})).is_empty());
        }
        for (index, end, deleted) in pages {
            let project = projects[index];
            let page = (1..=end).map(|position| json!({
                "position":position, "deleted": deleted && position == end, "text":"@Build",
            })).collect::<Vec<_>>();
            let snapshot = json!({"messages":page});
            let fresh = mentions.observe(project, &snapshot);
            let expected = page.iter().filter(|post| {
                delivered.insert((project, post["position"].as_u64().unwrap())) && post["deleted"] != true
            }).collect::<Vec<_>>();
            assert_eq!(fresh, expected);
        }
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_working_agent_gets_the_project_message_that_names_its_terminal_unless_it_asks() {
    use crate::terminal::{ProgramState, ProgramStatus};
    let (mut runtime, storage) = registry_fixture();
    let mut changes = changes_of(&mut runtime);
    let (id, terminal, project) = shared_agent(&mut runtime, storage.path()).await;
    let snapshot = |messages: Value| json!({"projectId": project, "messages": messages});
    runtime.note_mentions(&snapshot(
        json!([{"position": 1, "text": "hello", "authorId": "ana", "authorName": "Ana"}]),
    ));
    runtime.note_mentions(&snapshot(json!([
        {"position": 2, "text": "@Build please print came-through", "authorId": "ana", "authorName": "Ana"},
        {"position": 3, "text": "@Build from itself", "authorId": "ana", "authorName": "Ana", "terminalId": id},
        {"position": 4, "text": "@Build from someone who is not a friend", "authorId": "bo", "authorName": "Bo"},
    ])));
    assert!(
        runtime.mentions.waiting.is_empty(),
        "a mention waits for the signed records of its author"
    );
    complete_next_job(&mut runtime).await;
    assert!(
        runtime.mentions.waiting.is_empty(),
        "without the signed records, the agent gets nothing"
    );
    assert_eq!(
        std::mem::take(&mut runtime.mentions.unchecked).len(),
        1,
        "a check that could not start comes again"
    );

    let approve = async |runtime: &mut Runtime| {
        let mut job = timeout(Duration::from_secs(10), runtime.jobs.join_next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let Completion::Mentioned { answers, .. } = &mut job.completion else {
            panic!("expected an identity check")
        };
        answers.insert(
            (Uuid::parse_str(&project).unwrap(), "ana".to_owned()),
            Some(true),
        );
        runtime.complete(job);
    };
    runtime.note_mentions(&snapshot(json!([
        {"position": 5, "text": "@Build before unsharing", "authorId": "ana", "authorName": "Ana"}
    ])));
    approve(&mut runtime).await;
    assert_eq!(runtime.mentions.waiting[&id].len(), 1);
    runtime.note_mentions(&snapshot(json!([
        {"position": 6, "text": "@Build checking during unsharing", "authorId": "ana", "authorName": "Ana"}
    ])));
    // Revoking only this author must retire both an approved, blocked
    // message and an outstanding check, even if the person joins again.
    for users in [vec![], vec!["ana".to_owned()]] {
        runtime.sharing_changed(SessionSharing {
            session: id,
            incarnation: terminal.incarnation_id,
            shared_with: users,
            project: Some(Uuid::parse_str(&project).unwrap()),
            project_sequence: 1,
        });
    }
    approve(&mut runtime).await;
    assert!(runtime.mentions.waiting.is_empty());

    runtime.note_mentions(&snapshot(json!([
        {"position": 7, "text": "@Build checking during move", "authorId": "ana", "authorName": "Ana"}
    ])));
    let local = runtime.local.get_mut(&id).unwrap();
    local.set_project(id, Some(Uuid::now_v7().to_string()), &mut runtime.mentions);
    local.set_project(id, Some(project.clone()), &mut runtime.mentions);
    approve(&mut runtime).await;
    assert!(
        runtime.mentions.waiting.is_empty(),
        "rejoining does not revive earlier work"
    );

    runtime.note_mentions(&snapshot(json!([
        {"position": 8, "text": "@Build cleared while checking", "authorId": "ana", "authorName": "Ana"}
    ])));
    runtime.note_mentions(&json!({"projectId":project, "clearedPosition":8, "messages":[]}));
    approve(&mut runtime).await;
    assert!(
        runtime.mentions.waiting.is_empty(),
        "clearing the chat must retire a mention awaiting approval"
    );

    runtime.note_mentions(&snapshot(json!([
        {"position": 9, "text": "@Build before leaving the project", "authorId": "ana", "authorName": "Ana"}
    ])));
    approve(&mut runtime).await;
    runtime.take_project_marks(json!({"projects":[],"projectsTruncated":true}));
    assert_eq!(runtime.mentions.waiting[&id].len(), 1);
    runtime.take_project_marks(json!({"projects":[]}));
    assert!(runtime.mentions.waiting.is_empty());
    runtime.note_mentions(&snapshot(json!([
        {"position": 9, "text": "@Build before leaving the project", "authorId": "ana", "authorName": "Ana"}
    ])));
    assert!(
        runtime.jobs.is_empty(),
        "rejoining does not forward history"
    );

    runtime.note_mentions(&snapshot(json!([
        {"position": 10, "text": "@Build deleted before approval", "authorId": "ana", "authorName": "Ana"},
        {"position": 11, "text": "@Build please print came-through", "authorId": "ana", "authorName": "Ana"}
    ])));
    runtime.note_mentions(
        &json!({"projectId":project, "replacements":[{"position":10, "deleted":true}]}),
    );
    approve(&mut runtime).await;
    assert_eq!(runtime.mentions.waiting[&id].len(), 1);
    assert_eq!(runtime.mentions.waiting[&id][0].position, 11);
    assert!(
        runtime.jobs.is_empty(),
        "an agent without a state gets nothing"
    );
    let set = |runtime: &mut Runtime, state| {
        runtime.local.get_mut(&id).unwrap().entry.program_status = Some(ProgramStatus {
            state,
            kind: None,
            progress: None,
            title: None,
            message: None,
        });
    };
    set(&mut runtime, ProgramState::Blocked);
    runtime.tell_mentions();
    assert!(
        runtime.jobs.is_empty(),
        "an agent that asks a person gets nothing"
    );

    // The test entry and the underlying PTY must both be ready for messages.
    timeout(Duration::from_secs(10), async {
        while !matches!(changes.recv().await.unwrap(),
            SessionChange::Status { id: who, status: Some(status) }
                if who == id && status.state == ProgramState::Working)
        {}
    })
    .await
    .unwrap();
    let mut subscription = terminal.subscribe().await.unwrap();
    set(&mut runtime, ProgramState::Working);
    runtime.tell_mentions();
    complete_next_job(&mut runtime).await;
    assert!(!runtime.mentions.waiting.contains_key(&id));
    let bytes = receive_text(&mut subscription, b"came-through").await;
    assert!(String::from_utf8_lossy(&bytes).contains("[Kodosi] Message from Ana in the project"));
    terminal.close().await.unwrap();
    drop(terminal);
}

#[tokio::test]
async fn a_mention_whose_check_gets_no_answer_waits_a_while_for_a_later_check() {
    let (mut runtime, _root) = registry_fixture();
    let unanswered = tempfile::tempdir().unwrap();
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = closed.local_addr().unwrap();
    drop(closed);
    runtime.network = BackendClient::new(BackendConfig {
        api_url: format!("http://{address}/").parse().unwrap(),
        issuer: format!("http://{address}"),
        client_id: "test".into(),
        scopes: vec![],
        data_root: unanswered.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    runtime.scope.network_generation = runtime.network.generation();
    runtime.network.assume_identity(crate::network::Identity {
        user_id: "owner".to_owned(),
        device_id: "this-device".to_owned(),
        display_name: "You".to_owned(),
        enrolled: true,
    });
    let unchecked = messages::Unchecked {
        terminal: Uuid::now_v7(),
        mention: relay::Mention {
            author: "ana".to_owned(),
            project: "Launch".to_owned(),
            project_id: Uuid::now_v7(),
            from: relay::Sender::Person("Ana".to_owned()),
            text: "@Build hello".to_owned(),
            position: 2,
        },
        since: Instant::now(),
    };
    runtime.mentions.wait_for_check(unchecked.clone());
    runtime.check_mentions();
    assert_eq!(runtime.mentions.unchecked, Vec::new());
    let checked = timeout(Duration::from_secs(30), runtime.jobs.join_next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let Completion::Mentioned { id, answers } = checked.completion else {
        panic!("expected an identity check")
    };
    runtime.mentions.checked(id, &answers);
    assert_eq!(
        runtime.mentions.unchecked,
        [unchecked.clone()],
        "a mention whose check gets no answer comes back for a later check"
    );
    assert!(
        runtime
            .mentions
            .start_check(unchecked.since + messages::CHECK_PATIENCE)
            .is_none(),
        "a mention waits only a while"
    );
}
