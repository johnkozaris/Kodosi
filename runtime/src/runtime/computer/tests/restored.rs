use super::*;

#[tokio::test]
async fn a_busy_restore_waits_for_capacity_and_a_failed_start_keeps_the_session() {
    let (mut runtime, _storage) = registry_fixture();
    let root = &runtime.here.config.data_root;
    let id = Uuid::now_v7();
    let screen = runtime.here.restore.screen_file(id);
    std::fs::create_dir_all(screen.parent().unwrap()).unwrap();
    std::fs::write(&screen, b"Build output").unwrap();
    let list = root.join("terminals.json");
    std::fs::write(&list, json!([{"name":"Build","id":id}]).to_string()).unwrap();
    runtime.here.restore = restore::Restore::load(root);
    for _ in 0..MAX_JOBS {
        runtime.spawn(std::future::pending::<()>(), |_, (), _| {});
    }

    runtime.restore_saved();
    runtime.save_terminals(HashMap::new());
    runtime.here.restore.keep_screens(Vec::new());
    runtime.here.restore.finish(false).await;
    let saved: Vec<restore::Saved> = serde_json::from_slice(&std::fs::read(list).unwrap()).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].id, id);
    assert_eq!(std::fs::read(&screen).unwrap(), b"Build output");

    runtime.jobs.shutdown().await;
    let (app, _lifetime) = joined(&mut runtime, Origin::App);
    let mut events = runtime.events.subscribe();
    runtime.here.config.initial_shell = Some(
        runtime
            .here
            .config
            .home
            .join("missing-shell")
            .to_string_lossy()
            .into_owned(),
    );
    runtime.catch_up();
    assert_eq!(runtime.here.creating.len(), 1);
    complete_next_job(&mut runtime).await;
    runtime.catch_up();
    assert!(runtime.here.creating.is_empty() && runtime.here.local.is_empty());
    assert!(heard_by(&mut events).iter().any(|(recipient, event)| {
        *recipient == Some(app) && event["type"] == "session.notice"
    }));
    runtime.save_terminals(HashMap::new());
    runtime.here.restore.keep_screens(Vec::new());
    runtime.here.restore.finish(false).await;
    let mut next = restore::Restore::load(&runtime.here.config.data_root);
    assert_eq!(next.take(), saved);
    assert_eq!(std::fs::read(&screen).unwrap(), b"Build output");

    next.save(Vec::new());
    next.keep_screens(Vec::new());
    assert!(screen.exists());
    next.finish(false).await;
    assert!(!screen.exists());
}

#[tokio::test]
async fn an_unreadable_session_list_cannot_discard_the_files_and_screen_of_a_session() {
    let root = tempfile::tempdir().unwrap();
    let id = Uuid::now_v7();
    let folder = crate::terminal::files_root(root.path()).join(id.to_string());
    std::fs::create_dir_all(&folder).unwrap();
    restore::Restore::load(root.path())
        .keep_returning(root.path())
        .await;
    assert!(folder.is_dir());
    let list = root.path().join("terminals.json");
    std::fs::write(&list, b"[{").unwrap();
    let mut host = restore::Restore::load(root.path());
    let screen = host.screen_file(id);
    std::fs::create_dir_all(screen.parent().unwrap()).unwrap();
    std::fs::write(&screen, b"work").unwrap();
    host.keep_returning(root.path()).await;
    host.save(Vec::new());
    assert!(host.ready_for_update());
    host.finish(true).await;
    host.keep_screens(Vec::new());
    assert_eq!(std::fs::read(&list).unwrap(), b"[{");
    assert!(!root.path().join("updating.json").exists());
    assert!(folder.is_dir());
    assert!(screen.exists());
}

#[tokio::test]
async fn the_files_sent_to_a_session_stay_where_its_agent_read_them_while_it_comes_back() {
    let root = tempfile::tempdir().unwrap();
    let files = crate::terminal::files_root(root.path());
    let (first, again, closed) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    for folder in [first, closed] {
        std::fs::create_dir_all(files.join(folder.to_string())).unwrap();
        std::fs::create_dir_all(super::local::canvas_folder(&files.join(folder.to_string())))
            .unwrap();
    }
    let mut host = restore::Restore::load(root.path());
    let path = "/long-directory".repeat(58);
    let sessions = (0..MAX_SESSIONS).map(|n| restore::Saved {
        id: if n == 0 { again } else { Uuid::now_v7() },
        name: "Fix login".to_owned(),
        folder: None,
        sharing: None,
        owner: None,
        line: None,
        worktree: None,
        files: (n == 0).then_some(first),
        canvas: (0..crate::canvas::MOST_ITEMS)
            .map(|index| format!("{path}/document-{index}.md"))
            .collect(),
        canvas_pick: Some(0),
        browser: None,
        screen: false,
        chat: None,
        quiet_settings: None,
        busy: false,
    });
    host.save(sessions.collect());
    host.finish(false).await;

    let mut loaded = restore::Restore::load(root.path());
    loaded.keep_returning(root.path()).await;
    let returning = loaded.take();
    assert_eq!(returning.len(), MAX_SESSIONS);
    assert_eq!(returning[0].canvas_pick, Some(0));
    assert!(super::local::canvas_folder(&files.join(first.to_string())).is_dir());
    assert!(!super::local::canvas_folder(&files.join(closed.to_string())).exists());
    let kept = files.join(first.to_string()).is_dir();
    let left = files.join(closed.to_string()).exists();
    drop(std::fs::remove_dir_all(&files));
    assert!(
        kept,
        "the session came back as another, with the files of the first"
    );
    assert!(!left, "a session that does not come back keeps no files");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restored_terminal_rejoins_its_project_for_its_account_and_leaves_a_refused_project() {
    let (mut runtime, storage) = registry_fixture();
    let replaced = Uuid::now_v7();
    let fields = json!({"restoredFrom": replaced});
    let (id, terminal) = session_here(&mut runtime, &[], storage.path(), fields).await;
    let (chosen, incarnation) = (Uuid::now_v7().to_string(), terminal.incarnation_id);
    let local = runtime.here.local.get_mut(&id).unwrap();
    local.published = false;
    local.wanted = restore::Sharing::of(Some(&"owner".to_owned()), Some(&chosen), &[]);
    assert_eq!(
        runtime.here.local[&id].publication(id).0.restored_from,
        Some(replaced)
    );
    let project_of = |runtime: &Runtime| runtime.here.local[&id].entry.project_id.clone();
    for user in [None, Some("someone else")] {
        runtime.scope.user = user.map(str::to_owned);
        runtime.apply_wanted();
        assert_eq!(project_of(&runtime), None);
    }
    runtime.scope.user = Some("owner".to_owned());
    runtime.apply_wanted();
    assert_eq!(project_of(&runtime), Some(chosen.clone()));
    assert!(runtime.here.local[&id].wanted.is_none());

    runtime.published(id, incarnation, Err(crate::network::Error::Busy));
    assert_eq!(project_of(&runtime), Some(chosen));
    runtime.published(id, incarnation, Err(refused_by_server()));
    assert_eq!(project_of(&runtime), None);
    terminal.close().await.unwrap();
    drop(terminal);
}

#[test]
fn a_restored_agent_continues_its_conversation_or_lists_them() {
    use crate::agents::Agent;
    let id = "0198f0c4-5e6f-7a8b-9c0d-1e2f3a4b5c6d";
    let line =
        |agent, command, conversation| crate::agents::resume_line(agent, command, conversation);
    let zsh = crate::agents::Notes {
        shell: "/bin/zsh".into(),
        ..crate::agents::Notes::default()
    };
    let zsh = &zsh;
    assert_eq!(
        crate::agents::usual_line("copilot", zsh).unwrap(),
        "copilot --resume"
    );
    assert_eq!(
        crate::agents::usual_line("claude", zsh).unwrap(),
        "claude --resume"
    );
    assert_eq!(crate::agents::usual_line("vim", zsh), None);
    let home = Path::new("/home/ana");
    let restart = |agent, account: &str, arguments: &[&str]| {
        let arguments = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();
        crate::agents::restart_command(
            agent,
            home,
            &home.join(account),
            &arguments,
            &crate::agents::AgentSettings::default(),
            zsh,
        )
    };
    let claude = restart(
        Agent::Claude,
        ".claude",
        &["claude", "--model", "opus", "--effort", "high"],
    );
    assert_eq!(
        line(Agent::Claude, &claude, Some(id)).unwrap(),
        format!("claude --model opus --effort high --resume {id}")
    );
    let codex = restart(
        Agent::Codex,
        ".codex",
        &[
            "codex",
            "-m",
            "gpt-5.6-sol",
            "-c",
            "model_reasoning_effort=high",
        ],
    );
    assert_eq!(
        line(Agent::Codex, &codex, None).unwrap(),
        "codex -m gpt-5.6-sol -c model_reasoning_effort=high --no-daemon -c \"developer_instructions=$KODOSI_AGENT_CONTEXT\" resume"
    );
}

#[test]
fn a_codex_that_comes_back_through_its_server_keeps_the_permissions_of_its_conversation() {
    use crate::agents::Agent;
    let id = "019f0000-0000-7000-8000-000000000001";
    let home = Path::new("/home/ana");
    let served = crate::agents::Notes {
        shell: "/bin/zsh".into(),
        codex_servers: Some("unix:///tmp/kodosi-501-a/codex-".to_owned()),
        ..crate::agents::Notes::default()
    };
    let command = crate::agents::restart_command(
        Agent::Codex,
        home,
        &home.join(".codex"),
        &[
            "codex",
            "-m",
            "gpt-5.6-sol",
            "-a",
            "on-request",
            "-s",
            "read-only",
        ]
        .map(str::to_owned),
        &crate::agents::AgentSettings {
            permissions: Some(crate::agents::Permissions::Auto),
            ..crate::agents::AgentSettings::default()
        },
        &served,
    );
    assert_eq!(
        crate::agents::resume_line(Agent::Codex, &command, Some(id)).unwrap(),
        format!("codex -m gpt-5.6-sol --remote \"$KODOSI_CODEX_SERVER\" resume {id}")
    );
}
