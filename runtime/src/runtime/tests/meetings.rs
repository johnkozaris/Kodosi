use super::*;

#[tokio::test]
async fn only_the_recording_app_writes_the_meeting_and_its_exit_ends_the_call() {
    let (mut runtime, _root) = registry_fixture();
    let mut events = runtime.events.subscribe();
    let app = CancellationToken::new();
    let owner = Uuid::now_v7();
    let mut answer = |runtime: &mut Runtime, command: Command, origin: Origin| {
        let command = as_client(runtime, command);
        runtime.command(&command, owner, app.clone(), origin);
        std::iter::from_fn(|| events.try_recv().ok())
            .map(|event| serde_json::to_value(event).unwrap())
            .find(|event| event["type"] == "meeting.result" || event["type"] == "meeting.error")
            .expect("the command gets its answer")
    };
    let start = || Command::MeetingStart {
        request_id: Uuid::now_v7().to_string(),
        target: None,
        source: "Zoom".to_owned(),
        utc_offset_minutes: 60,
        notes: false,
        room: false,
    };
    assert_eq!(
        answer(&mut runtime, start(), Origin::Command)["type"],
        "meeting.error"
    );
    let started = answer(&mut runtime, start(), Origin::App);
    let listen = &started["meeting"];
    assert_eq!(runtime.meeting_state()["call"], listen["call"]);
    assert!(runtime.dosi.works());
    assert_eq!(listen["source"], "Zoom");
    assert!(listen["since"].is_i64());
    let call = listen["call"].as_str().unwrap().to_owned();
    let file = Path::new(listen["file"].as_str().unwrap());
    let heard = answer(
        &mut runtime,
        Command::MeetingHeard {
            request_id: Uuid::now_v7().to_string(),
            call: call.clone(),
            side: crate::protocol::ListenSide::Others,
            words: vec![crate::protocol::ListenWord {
                text: " We ship on Friday.".to_owned(),
                start: 0,
                end: 1_200,
                speaker: Some(0),
            }],
            until: 1_300,
        },
        Origin::App,
    );
    assert_eq!(heard["type"], "meeting.result");
    let stopped = answer(
        &mut runtime,
        Command::MeetingStop {
            incomplete: false,
            request_id: Uuid::now_v7().to_string(),
            call,
        },
        Origin::App,
    );
    assert_eq!(stopped["type"], "meeting.result");
    assert!(
        std::fs::read_to_string(file)
            .unwrap()
            .contains("Speaker 1:** We ship on Friday.")
    );

    let started = answer(&mut runtime, start(), Origin::App);
    let silent = Path::new(started["meeting"]["file"].as_str().unwrap());
    assert_ne!(file, silent);
    assert!(silent.exists());
    app.cancel();
    runtime.consumer_left();
    assert!(runtime.meeting.is_none());
    assert!(!runtime.dosi.works());
    assert!(!silent.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_meeting_stop_keeps_the_last_line_and_waits_to_ask_for_notes() {
    use crate::protocol::{ListenSide, ListenWord, MeetingTarget};
    let (mut runtime, root) = registry_fixture();
    let (id, terminal, _) = shared_agent(&mut runtime, root.path()).await;
    let (owner, app) = joined(&mut runtime, Origin::App);
    let mut events = runtime.events.subscribe();
    let mut command = |runtime: &mut Runtime, command| {
        runtime.command(
            &as_client(runtime, command),
            owner,
            app.clone(),
            Origin::App,
        );
        heard_by(&mut events)
            .into_iter()
            .map(|(_, event)| event)
            .find(|event| event["type"] == "meeting.result" || event["type"] == "meeting.error")
            .unwrap()
    };
    let started = command(
        &mut runtime,
        Command::MeetingStart {
            request_id: Uuid::now_v7().to_string(),
            target: Some(MeetingTarget {
                session_id: id.to_string(),
                incarnation_id: terminal.incarnation_id.to_string(),
                agent: crate::agents::Agent::Claude,
            }),
            source: "Room".into(),
            utc_offset_minutes: 0,
            notes: true,
            room: true,
        },
    );
    let call = started["meeting"]["call"].as_str().unwrap();
    let file = Path::new(started["meeting"]["file"].as_str().unwrap());
    let heard = |text: &str, start, until| Command::MeetingHeard {
        request_id: Uuid::now_v7().to_string(),
        call: call.into(),
        side: ListenSide::Others,
        words: vec![ListenWord {
            text: text.into(),
            start,
            end: start + 500,
            speaker: Some(1),
        }],
        until,
    };
    let stop = || Command::MeetingStop {
        incomplete: false,
        request_id: Uuid::now_v7().to_string(),
        call: call.into(),
    };
    command(&mut runtime, heard("Two people voted yes.", 0, 2500));
    command(
        &mut runtime,
        heard("The motion was not approved.", 3000, 3600),
    );
    let saved = file.with_extension("saved");
    std::fs::rename(file, &saved).unwrap();
    std::fs::create_dir(file).unwrap();
    // Displacement alone can be recovered. A failed Stop must preserve both older
    // recovery files as well as the unsaved line until the original returns.
    let backups = [
        file.with_extension("md.part"),
        file.with_extension(format!("{call}.md.part")),
    ];
    for backup in &backups {
        std::fs::write(backup, "Previous recovery").unwrap();
    }
    for _ in 0..2 {
        assert_eq!(command(&mut runtime, stop())["type"], "meeting.error");
        assert_eq!(runtime.meeting_state()["call"], call);
        assert!(runtime.jobs.is_empty());
    }
    std::fs::remove_dir(file).unwrap();
    std::fs::rename(saved, file).unwrap();
    assert_eq!(command(&mut runtime, stop())["type"], "meeting.result");
    assert!(runtime.meeting.is_none());
    for backup in backups {
        assert_eq!(
            std::fs::read_to_string(backup).unwrap(),
            "Previous recovery"
        );
    }
    let transcript = std::fs::read_to_string(file).unwrap();
    assert_eq!(transcript.matches("Two people voted yes.").count(), 1);
    assert_eq!(
        transcript.matches("The motion was not approved.").count(),
        1
    );
    assert_eq!(runtime.jobs.len(), 1);
    terminal.close().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_shared_agent_meeting_without_dosi_cannot_follow_a_replacement_or_another_recorder() {
    use crate::protocol::{ListenSide, ListenWord, MeetingTarget};
    let (mut runtime, root) = registry_fixture();
    runtime
        .dosi
        .turn(false, &mut crate::dosi::Output::default());
    let (id, terminal, _) = shared_agent(&mut runtime, root.path()).await;
    let (owner, app) = joined(&mut runtime, Origin::App);
    let (other, other_app) = joined(&mut runtime, Origin::App);
    let mut events = runtime.events.subscribe();
    let start = Command::MeetingStart {
        request_id: Uuid::now_v7().to_string(),
        target: Some(MeetingTarget {
            session_id: id.to_string(),
            incarnation_id: terminal.incarnation_id.to_string(),
            agent: crate::agents::Agent::Claude,
        }),
        source: "Room".into(),
        utc_offset_minutes: 0,
        notes: true,
        room: true,
    };
    runtime.command(
        &as_client(&runtime, start.clone()),
        owner,
        app.clone(),
        Origin::App,
    );
    let (_, reply) = heard_by(&mut events)
        .into_iter()
        .find(|(_, event)| event["type"] == "meeting.result")
        .unwrap();
    let call = reply["meeting"]["call"].as_str().unwrap().to_owned();
    let file = Path::new(reply["meeting"]["file"].as_str().unwrap());
    assert!(file.starts_with(&runtime.config.data_root));
    assert!(!runtime.dosi.works());
    let heard = |text: &str| Command::MeetingHeard {
        request_id: Uuid::now_v7().to_string(),
        call: call.clone(),
        side: ListenSide::Others,
        words: vec![ListenWord {
            text: text.into(),
            start: 50,
            end: 500,
            speaker: Some(4),
        }],
        until: 3000,
    };
    runtime.command(
        &as_client(&runtime, heard("not ours")),
        other,
        other_app,
        Origin::App,
    );
    runtime.command(
        &as_client(&runtime, heard("Friday works.")),
        owner,
        app.clone(),
        Origin::App,
    );
    let saved = std::fs::read_to_string(file).unwrap();
    assert!(saved.contains("Speaker 1:** Friday works.") && !saved.contains("not ours"));

    runtime.local.get_mut(&id).unwrap().entry.incarnation_id = Uuid::now_v7().to_string();
    runtime.check_meeting_target();
    assert!(runtime.meeting.is_none());
    assert!(
        runtime.jobs.is_empty(),
        "no request for notes goes to a replacement"
    );
    runtime.command(
        &as_client(&runtime, heard("late")),
        owner,
        app.clone(),
        Origin::App,
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), saved);
    assert!(runtime.meeting_command(&start, owner, app).is_err());
    terminal.close().await.unwrap();
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn meeting_controls_require_acknowledgement_and_only_the_addressed_app_can_reply() {
    use crate::protocol::{MeetingAction, MeetingReport};
    let (mut runtime, _root) = registry_fixture();
    let (recorder, app) = joined(&mut runtime, Origin::App);
    let (agent, cli) = joined(&mut runtime, Origin::Command);
    let ticket = Uuid::now_v7().to_string();
    let start = |everyone_knows| Command::MeetingControl {
        request_id: ticket.clone(),
        target: None,
        action: MeetingAction::Start {
            source: "room".into(),
            notes: false,
            everyone_knows,
        },
    };
    assert!(start(false).validate().is_err());
    let mut events = runtime.events.subscribe();
    runtime.command(
        &as_client(&runtime, start(true)),
        agent,
        cli.clone(),
        Origin::Command,
    );
    let request = heard_by(&mut events);
    assert_eq!(request[0].0, Some(recorder));
    assert_eq!(request[0].1["ticket"], ticket);
    let reply = || Command::MeetingReply {
        request_id: Uuid::now_v7().to_string(),
        ticket: ticket.clone(),
        report: MeetingReport::Preparing,
    };
    runtime.command(&as_client(&runtime, reply()), agent, cli, Origin::Command);
    runtime.command(
        &as_client(&runtime, reply()),
        Uuid::now_v7(),
        CancellationToken::new(),
        Origin::App,
    );
    assert!(
        heard_by(&mut events)
            .iter()
            .all(|(_, response)| response["type"] == "meeting.error")
    );
    runtime.command(&as_client(&runtime, reply()), recorder, app, Origin::App);
    let result = heard_by(&mut events);
    assert_eq!(result[0].0, Some(agent));
    assert_eq!(result[0].1["report"]["state"], "preparing");
    assert_eq!(result[0].1["requestId"], ticket);
}
