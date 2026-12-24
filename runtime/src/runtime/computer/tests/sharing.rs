use super::*;
use crate::runtime::{sharing::Facts, tests::approvals::*};

/// A session that this computer started itself, as a command of the app starts it.
#[cfg(unix)]
async fn running_here(runtime: &mut Runtime) -> Uuid {
    runtime.here.config.initial_shell = Some(SHELL.to_owned());
    let start = Command::CreateSession {
        request_id: Uuid::now_v7().to_string(),
        name: "Here".to_owned(),
        working_dir: None,
        project_id: None,
        resume: None,
        branch: None,
        worktrees: None,
        command: None,
        agent: None,
        prompt: None,
        like: None,
        size: None,
    };
    runtime
        .clients
        .expect_answer(start.request_id(), &Client::new(Origin::App))
        .unwrap();
    runtime.apply(&start).unwrap();
    timeout(Duration::from_secs(20), async {
        while runtime.here.local.is_empty() {
            complete_next_job(runtime).await;
        }
    })
    .await
    .unwrap();
    *runtime.here.local.keys().next().unwrap()
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn browser_scope_follows_the_last_share_even_when_the_project_update_arrives_first() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let id = running_here(&mut runtime).await;
    let terminal = runtime.here.local[&id].terminal.clone();
    let incarnation = terminal.incarnation_id;
    let shared = terminal.canvas.desktop.sharing();
    let project = |project: Option<Uuid>, project_sequence| SessionSharing {
        session: id,
        incarnation,
        shared_with: vec![],
        project,
        project_sequence,
    };
    runtime.sharing_changed(project(Some(Uuid::now_v7()), 1));
    assert!(runtime.publications.administer(id));
    runtime.sharing_changed(project(None, 2));
    assert!(*shared.borrow(), "detaching has not succeeded yet");

    let scope = runtime.scope.clone();
    let finish = |runtime: &mut Runtime, command: Command| {
        runtime.network_completed(
            &scope,
            &command,
            true,
            scope.network_generation,
            Ok(BackendReply {
                generation: scope.network_generation,
                user_id: scope.user.clone(),
                events: vec![],
                answer: crate::network::Answered::Done,
            }),
        );
    };
    finish(
        &mut runtime,
        Command::AttachSession {
            request_id: Uuid::now_v7().to_string(),
            session_id: id.to_string(),
            expected_runtime_incarnation_id: incarnation.to_string(),
            project_id: None,
            expected_project_id: None,
            expected_user_ids: vec![],
        },
    );
    assert!(!*shared.borrow(), "the session left the project");
    for users in [vec!["friend".to_owned()], vec![]] {
        let expected = !users.is_empty();
        let mut confirmed = project(None, 2);
        confirmed.shared_with = users;
        runtime.sharing_changed(confirmed);
        finish(
            &mut runtime,
            Command::ShareSession {
                request_id: Uuid::now_v7().to_string(),
                session_id: id.to_string(),
                expected_runtime_incarnation_id: incarnation.to_string(),
                user_ids: vec!["friend".into()],
                expected_user_ids: vec![],
            },
        );
        assert_eq!(
            *shared.borrow(),
            expected,
            "the admitted audience wins over the requested one"
        );
        runtime.replace_remotes(vec![RemoteSession {
            id,
            incarnation_id: incarnation,
            shared_with: vec![],
            ..my_terminal("laptop")
        }]);
        assert_eq!(
            *shared.borrow(),
            expected,
            "a late list cannot make an admitted viewer private"
        );
    }
    terminal.close().await.unwrap();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_counts_the_project_of_a_terminal_here_as_this_computer_keeps_it() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let id = running_here(&mut runtime).await;
    let team = Uuid::now_v7();
    runtime.here.local.get_mut(&id).unwrap().access.project = Some(team.to_string());
    let again = Command::AttachSession {
        request_id: Uuid::now_v7().to_string(),
        session_id: id.to_string(),
        expected_runtime_incarnation_id: runtime.here.local[&id]
            .terminal
            .incarnation_id
            .to_string(),
        project_id: Some(team.to_string()),
        expected_project_id: Some(team.to_string()),
        expected_user_ids: vec![],
    };
    assert_eq!(
        question(&runtime, &Facts::default(), &again),
        None,
        "the project that has the terminal already asks nothing, also with nothing read"
    );

    let (address, _sent) = friend_server("carl", false).await;
    let storage = tempfile::tempdir().unwrap();
    reaching(&mut runtime, &address, &storage);
    let facts = read_for(&runtime, &befriend("carl", false)).await;
    assert_eq!(
        facts.members.get(&team).map(|people| {
            people
                .listed
                .iter()
                .map(|member| member.handle.as_str())
                .collect::<Vec<_>>()
        }),
        Some(vec!["carl"]),
        "a friend request reads who is in the project of a terminal here, to say if the person gets it"
    );
    let terminal = runtime.here.local.remove(&id).unwrap().terminal;
    terminal.close().await.unwrap();
    drop(terminal);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_of_the_kodosi_command_asks_before_another_account_takes_the_terminals_here() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let id = running_here(&mut runtime).await;
    runtime.here.terminals_owner = Some("owner".to_owned());
    let mut events = runtime.clients.listen();
    let signing = |user: &str| {
        let (reply, answer) = oneshot::channel();
        let sign_in = crate::network::SignIn {
            user_id: user.to_owned(),
            handle: "intruder".to_owned(),
            request_id: Uuid::now_v7().to_string(),
            reply,
        };
        (sign_in, answer)
    };
    let decided = |runtime: &mut Runtime, origin: Origin, user: &str| {
        runtime.here.sign_in_origin = Some(origin);
        let (sign_in, mut answer) = signing(user);
        runtime.sign_in_asked(sign_in);
        answer
            .try_recv()
            .map(|answer| answer.map_err(|error| error.text().to_string()))
    };
    assert!(matches!(
        decided(&mut runtime, Origin::App, "intruder"),
        Ok(Ok(()))
    ));
    assert!(matches!(
        decided(&mut runtime, Origin::Command, "owner"),
        Ok(Ok(()))
    ));
    assert_eq!(
        decided(&mut runtime, Origin::Command, "intruder"),
        Ok(Err(
            "Close the sessions on this computer, or sign in from the Kodosi app.".to_owned()
        )),
        "a computer without the app refuses while the sessions run"
    );

    let app = joined(&mut runtime, Origin::App);
    let (sign_in, mut refused) = signing("intruder");
    runtime.sign_in_asked(sign_in);
    let asked = heard_by(&mut events);
    runtime.command(&as_client(&runtime, allow(&asked[0].1, false)), app.clone());
    assert_eq!(
        refused
            .try_recv()
            .map(|answer| answer.map_err(|error| error.text().to_string())),
        Ok(Err("You did not allow this in Kodosi.".to_owned())),
        "the owner's no ends the sign-in"
    );
    heard_by(&mut events);

    let (sign_in, mut answer) = signing("intruder");
    runtime.sign_in_asked(sign_in);
    let asked = heard_by(&mut events);
    assert_eq!(asked[0].0, Some(app.id));
    assert_eq!(asked[0].1["operation"], "auth.login.start");
    includes(asked[0].1["title"].as_str().unwrap(), &["intruder"]);
    includes(
        asked[0].1["message"].as_str().unwrap(),
        &["session", "account", "full control"],
    );
    assert!(
        answer.try_recv().is_err(),
        "the sign-in waits for the owner"
    );
    runtime.command(&as_client(&runtime, allow(&asked[0].1, true)), app.clone());
    assert!(matches!(answer.try_recv(), Ok(Ok(()))));
    let terminal = runtime.here.local.remove(&id).unwrap().terminal;
    terminal.close().await.unwrap();
    drop(terminal);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_device_shares_a_terminal_of_this_computer_but_cannot_answer_its_questions() {
    let runtime = TestRuntime::new().await;
    let (session, incarnation) = runtime.create().await;
    let caller = runtime.handle.command_client(Origin::Device);
    let asked = Uuid::now_v7().to_string();
    let answer = caller
        .answer_call(
            json!({"type":"session.share","requestId":asked,"sessionId":session,
            "expectedRuntimeIncarnationId":incarnation,"userIds":[Uuid::now_v7()],"expectedUserIds":[]}),
        )
        .await;
    assert_eq!(
        (answer["type"].as_str(), answer["requestId"].as_str()),
        (Some("command.error"), Some(asked.as_str()))
    );
    assert_eq!(
        answer["message"]["$text"],
        publish::not_published().words(),
        "the computer that hosts the terminal shares it itself"
    );
    let answer = caller
        .answer_call(json!({"type":"sharing.answer","requestId":asked,
            "approvalId":Uuid::now_v7(),"allow":true}))
        .await;
    assert_eq!(answer["type"], "command.error");
    drop(caller);
    runtime.shutdown().await;
    drop(runtime);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_choice_of_a_project_never_counts_again_after_the_account_changed() {
    let (mut runtime, storage) = registry_fixture();
    let (id, terminal, _) = shared_agent(&mut runtime, storage.path()).await;
    runtime
        .here
        .local
        .get_mut(&id)
        .unwrap()
        .access
        .project_sequence = 7;
    runtime.account_comes_here();
    let access = &runtime.here.local[&id].access;
    assert!(
        !access.is_shared(),
        "nobody else has the session after the account changed"
    );
    assert_eq!(
        access.project_sequence, 7,
        "with the number gone the server could hand an older signed choice back"
    );
    terminal.close().await.unwrap();
}
