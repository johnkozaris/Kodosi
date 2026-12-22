use super::*;

#[tokio::test]
async fn a_busy_restore_waits_for_capacity_and_a_failed_start_keeps_the_session() {
    let (mut runtime, _storage) = registry_fixture();
    let root = &runtime.config.data_root;
    let id = Uuid::now_v7();
    let screen = runtime.restore.screen_file(id);
    std::fs::create_dir_all(screen.parent().unwrap()).unwrap();
    std::fs::write(&screen, b"Build output").unwrap();
    let list = root.join("terminals.json");
    std::fs::write(&list, json!([{"name":"Build","id":id}]).to_string()).unwrap();
    runtime.restore = restore::Restore::load(root);
    for _ in 0..MAX_JOBS {
        runtime.spawn(std::future::pending());
    }

    runtime.restore_saved();
    runtime.save_terminals(HashMap::new());
    runtime.restore.keep_screens(Vec::new());
    runtime.restore.finish(false).await;
    let saved: Vec<restore::Saved> = serde_json::from_slice(&std::fs::read(list).unwrap()).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].id, id);
    assert_eq!(std::fs::read(&screen).unwrap(), b"Build output");

    runtime.jobs.shutdown().await;
    let (app, _lifetime) = joined(&mut runtime, Origin::App);
    let mut events = runtime.events.subscribe();
    runtime.config.initial_shell = Some(
        runtime
            .config
            .home
            .join("missing-shell")
            .to_string_lossy()
            .into_owned(),
    );
    runtime.catch_up();
    assert_eq!(runtime.creating.len(), 1);
    complete_next_job(&mut runtime).await;
    runtime.catch_up();
    assert!(runtime.creating.is_empty() && runtime.local.is_empty());
    assert!(heard_by(&mut events).iter().any(|(recipient, event)| {
        *recipient == Some(app) && event["type"] == "session.notice"
    }));
    runtime.save_terminals(HashMap::new());
    runtime.restore.keep_screens(Vec::new());
    runtime.restore.finish(false).await;
    let mut next = restore::Restore::load(&runtime.config.data_root);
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
    let id = Uuid::now_v7();
    let terminal = TerminalSession::spawn(
        id,
        Uuid::now_v7(),
        PathBuf::from(SHELL),
        Vec::new(),
        storage.path().to_owned(),
        None,
        None,
        Vec::new(),
        Default::default(),
        stand_in_canvas(),
        crate::chat::SessionChat::alone(),
        runtime.look.watch(),
        std::env::temp_dir().join(Uuid::now_v7().to_string()),
        runtime.changes.clone(),
    )
    .await
    .unwrap();
    let replaced = Uuid::now_v7();
    let entry = listed_session(
        json!({"id": id, "incarnationId": terminal.incarnation_id, "restoredFrom": replaced}),
    );
    let chosen = Uuid::now_v7().to_string();
    let incarnation = terminal.incarnation_id;
    runtime.local.insert(
        id,
        Local {
            terminal: terminal.clone(),
            entry,
            creation: Command::ListSessions {
                request_id: Uuid::now_v7().to_string(),
            },
            published: false,
            project_sequence: 0,
            branch: None,
            wanted: restore::Sharing::of(Some(&"owner".to_owned()), Some(&chosen), &[]),
            conversation: restore::Conversation::default(),
            changed: crate::agents::AgentSettings::default(),
            runs: None,
            account_folder: None,
            marked: watch::channel(None).0,
            files: (Uuid::now_v7(), PathBuf::new()),
        },
    );
    assert_eq!(
        runtime.local[&id].publication(id).0.restored_from,
        Some(replaced)
    );
    let project_of = |runtime: &Runtime| runtime.local[&id].entry.project_id.clone();
    for user in [None, Some("someone else")] {
        runtime.scope.user = user.map(str::to_owned);
        runtime.apply_wanted();
        assert_eq!(project_of(&runtime), None);
    }
    runtime.scope.user = Some("owner".to_owned());
    runtime.apply_wanted();
    assert_eq!(project_of(&runtime), Some(chosen.clone()));
    assert!(runtime.local[&id].wanted.is_none());

    runtime.published(
        id,
        incarnation,
        false,
        Err(Error::Other("offline".to_owned())),
        true,
    );
    assert_eq!(project_of(&runtime), Some(chosen));
    runtime.published(
        id,
        incarnation,
        true,
        Err(Error::Invalid("gone".to_owned())),
        true,
    );
    assert_eq!(project_of(&runtime), None);
    terminal.close().await.unwrap();
    drop(terminal);
}

#[test]
fn a_restored_server_of_the_chat_loads_its_conversation_again() {
    let id = "c0ffee00-1111-4222-8333-444455556666";
    let line = |arguments: &[&str]| {
        let arguments = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();
        restore::resumed_server_line(
            &arguments,
            &crate::agents::AgentSettings::default(),
            id,
            Path::new("/bin/zsh"),
        )
    };
    assert_eq!(
        line(&[
            "kodosi",
            "acp",
            "--mode",
            "auto",
            "--",
            "agy",
            "acp",
            "--dangerously-skip-permissions"
        ])
        .unwrap(),
        format!("kodosi acp --resume {id} --mode auto -- agy acp --dangerously-skip-permissions")
    );
    assert_eq!(
        line(&[
            "kodosi",
            "acp",
            "--resume",
            "old",
            "--model=Gemini 3 Pro",
            "--",
            "agy",
            "acp"
        ])
        .unwrap(),
        format!("kodosi acp --resume {id} '--model=Gemini 3 Pro' -- agy acp")
    );
    assert_eq!(line(&["agy", "acp"]), None);
    assert_eq!(line(&["kodosi", "acp", "agy", "acp"]), None);
    let changed = crate::agents::AgentSettings {
        model: Some("claude-opus-5-5".to_owned()),
        permissions: Some(crate::agents::Permissions::Ask),
        ..crate::agents::AgentSettings::default()
    };
    let arguments = [
        "kodosi",
        "acp",
        "--prompt",
        "Fix the failing test",
        "--model",
        "gemini-4-neon",
        "--mode",
        "auto",
        "--",
        "agy",
        "acp",
    ]
    .map(str::to_owned);
    assert_eq!(
        restore::resumed_server_line(&arguments, &changed, id, Path::new("/bin/zsh")).unwrap(),
        format!("kodosi acp --resume {id} --model claude-opus-5-5 --mode= -- agy acp"),
        "the choices made while it ran come back with it, and its first prompt does not run again"
    );
}

#[test]
fn a_restored_antigravity_app_continues_the_conversation_that_it_showed() {
    let id = "c0ffee00-1111-4222-8333-444455556666";
    let line = |arguments: &[&str], changed: &crate::agents::AgentSettings| {
        let arguments = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();
        restore::resumed_app_line(&arguments, changed, id, Path::new("/bin/zsh"))
    };
    let settings = r#"{"title":{"command":"kodosi internal-title","type":"command"}}"#;
    let changed = crate::agents::AgentSettings {
        model: Some("claude-opus-5-5".to_owned()),
        ..crate::agents::AgentSettings::default()
    };
    assert_eq!(
        line(
            &[
                "agy",
                "--model",
                "gemini-4-neon",
                "--effort",
                "high",
                "--settings",
                settings,
                "-r",
                "old",
                "-i",
                "Fix the failing test",
            ],
            &changed
        )
        .unwrap(),
        format!("agy --effort high --settings '{settings}' --model claude-opus-5-5 --resume {id}"),
        "its first prompt does not run again"
    );
    assert_eq!(
        line(&["kodosi", "acp", "--", "agy", "acp"], &changed),
        None,
        "the chat's server resumes its own way"
    );
}

#[test]
fn a_restored_agent_continues_its_conversation_or_lists_them() {
    use crate::agents::Agent;
    let id = "0198f0c4-5e6f-7a8b-9c0d-1e2f3a4b5c6d";
    let line = |agent, command, conversation| restore::resume_line(agent, command, conversation);
    let zsh = crate::agents::Notes {
        shell: "/bin/zsh".into(),
        ..crate::agents::Notes::default()
    };
    let zsh = &zsh;
    assert_eq!(
        restore::usual_line("copilot", zsh).unwrap(),
        "copilot --resume"
    );
    assert_eq!(
        restore::usual_line("claude", zsh).unwrap(),
        "claude --resume"
    );
    assert_eq!(restore::usual_line("vim", zsh), None);
    let home = Path::new("/home/ana");
    let restart = |agent, account: &str, arguments: &[&str]| {
        let arguments = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();
        restore::restart_command(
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
    let command = restore::restart_command(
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
        restore::resume_line(Agent::Codex, &command, Some(id)).unwrap(),
        format!("codex -m gpt-5.6-sol --remote \"$KODOSI_CODEX_SERVER\" resume {id}")
    );
}

#[test]
fn a_terminal_comes_back_to_the_conversation_its_agent_had_when_the_agent_stops_first() {
    use restore::{AgentLine, Conversation};
    let now = Instant::now();
    let later = |seconds| now + Duration::from_secs(seconds);
    let named = |line: &str| {
        Some(AgentLine {
            line: line.to_owned(),
            named: true,
        })
    };
    let listing = || {
        Some(AgentLine {
            line: "copilot --resume".to_owned(),
            named: false,
        })
    };
    let chosen = |fresh, known: &Conversation, at| restore::chosen_line(fresh, known, at);

    let mut known = Conversation::default();
    assert_eq!(
        chosen(listing(), &known, now).as_deref(),
        Some("copilot --resume")
    );
    assert!(known.ask(now));
    assert!(!known.ask(later(11)));
    known.found(named("copilot --resume=A"));
    assert!(!known.ask(later(29)));
    assert!(known.ask(later(31)));
    known.found(None);

    assert_eq!(
        chosen(named("copilot --resume=B"), &known, now).as_deref(),
        Some("copilot --resume=B")
    );
    assert_eq!(
        chosen(listing(), &known, now).as_deref(),
        Some("copilot --resume=A")
    );
    assert_eq!(
        chosen(None, &known, now).as_deref(),
        Some("copilot --resume=A")
    );

    let quiet = PathBuf::from("/home/ana/.copilot/settings.json");
    known.program_changed(true, now, Some(quiet.clone()));
    assert_eq!(
        chosen(None, &known, later(9)).as_deref(),
        Some("copilot --resume=A")
    );
    assert_eq!(
        known.quiet_settings(later(9)),
        Some(quiet),
        "a quiet Copilot CLI comes back quiet"
    );
    assert_eq!(chosen(None, &known, later(11)), None);
    assert_eq!(known.quiet_settings(later(11)), None);

    known.program_changed(false, later(12), None);
    assert_eq!(
        chosen(listing(), &known, later(12)).as_deref(),
        Some("copilot --resume")
    );
}

#[test]
fn an_agent_whose_conversation_is_not_known_yet_comes_back_with_its_account_and_choices() {
    use restore::{AgentLine, Conversation};
    let now = Instant::now();
    let line = |line: &str, named| {
        Some(AgentLine {
            line: line.to_owned(),
            named,
        })
    };
    let chosen = |fresh, known: &Conversation| restore::chosen_line(fresh, known, now);
    let listing = "env CODEX_HOME=/home/ana/.codex-work codex -m gpt-5.6-sol --dangerously-bypass-approvals-and-sandbox resume";

    let mut known = Conversation::default();
    assert!(known.ask(now));
    known.found(line(listing, false));
    assert_eq!(
        chosen(None, &known).as_deref(),
        Some(listing),
        "a host that ends without asking keeps the account and the choices"
    );
    assert_eq!(
        chosen(line("codex -m gpt-5.6-terra resume", false), &known).as_deref(),
        Some("codex -m gpt-5.6-terra resume"),
        "a host that asks at its end takes the choices of that moment"
    );
    let named = format!("{listing} 0198f0c4-5e6f-7a8b-9c0d-1e2f3a4b5c6d");
    known.found(line(&named, true));
    assert_eq!(chosen(None, &known), Some(named));

    let mut ended = Conversation::default();
    ended.found(line(listing, false));
    ended.program_changed(true, now, None);
    assert_eq!(
        chosen(None, &ended),
        None,
        "an agent that ended before its conversation was known stays ended"
    );
}
