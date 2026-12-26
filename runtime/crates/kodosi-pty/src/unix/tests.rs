use std::{env, path::Path};

use rustix::io::fcntl_getfd;

use super::*;
use crate::Transfer;

fn start(program: &str) -> Start<'_> {
    Start {
        program: Path::new(program),
        arguments: &[],
        directory: None,
        rows: 24,
        cols: 80,
        environment: &[],
        prompt_marks: None,
        known: |_| None,
    }
}

async fn type_line(reader: &mut PtyReader, mut line: &[u8]) {
    let mut buffer = [0; 4096];
    while !line.is_empty() {
        match reader.transfer(&mut buffer, Some(line)).await.unwrap() {
            Transfer::Wrote(count) => line = &line[count..],
            Transfer::Read(count) => assert!(count > 0, "the shell ended before its input"),
        }
    }
}

async fn read_until(reader: &mut PtyReader, marker: &str) {
    let mut output = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !String::from_utf8_lossy(&output).contains(marker) {
        let mut bytes = [0; 4096];
        let count = tokio::time::timeout_at(deadline, reader.read(&mut bytes))
            .await
            .unwrap()
            .unwrap();
        assert!(count > 0, "{}", String::from_utf8_lossy(&output));
        output.extend_from_slice(&bytes[..count]);
    }
}

async fn end_by_force(pty: &mut KodosiPty, reader: &mut PtyReader) {
    pty.request_shutdown(ShutdownStage::Force).unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut buffer = [0; 4096];
    let mut readable = true;
    loop {
        tokio::select! {
            outcome = pty.wait_within(deadline.saturating_duration_since(tokio::time::Instant::now())) => {
                assert_eq!(
                    outcome.unwrap(),
                    WaitOutcome::Reaped,
                    "a process of the terminal outlived its forced shutdown"
                );
                return;
            }
            read = reader.read(&mut buffer), if readable => {
                readable = matches!(read, Ok(count) if count > 0);
            }
        }
    }
}

#[tokio::test]
async fn other_programs_of_the_host_do_not_inherit_a_terminal() {
    let (mut pty, mut reader) = KodosiPty::spawn(start("/bin/cat")).unwrap();
    for descriptor in [&pty.master, reader.fd.get_ref()] {
        assert!(fcntl_getfd(descriptor).unwrap().contains(FdFlags::CLOEXEC));
    }
    end_by_force(&mut pty, &mut reader).await;
}

#[tokio::test]
async fn stop_waits_for_background_job_groups_after_the_shell_exits() {
    let root = tempfile::tempdir().unwrap();
    let (mut pty, mut reader) = KodosiPty::spawn(Start {
        arguments: &["-i".to_owned()],
        directory: Some(root.path()),
        ..start("/bin/sh")
    })
    .unwrap();
    let command = b"sh -c 'trap \"\" HUP TERM; echo $$ > child; printf \"ready-%s\\n\" child; exec sleep 30' &\n";
    type_line(&mut reader, command).await;
    read_until(&mut reader, "ready-child").await;
    let child = std::fs::read_to_string(root.path().join("child"))
        .unwrap()
        .trim()
        .parse::<i32>()
        .unwrap();
    assert_ne!(
        unistd::getpgid(Some(Pid::from_raw(child)))
            .unwrap()
            .as_raw(),
        pty.child_pid as i32
    );
    pty.request_shutdown(ShutdownStage::Hangup).unwrap();
    tokio::time::timeout(Duration::from_secs(5), pty.child.as_mut().unwrap().wait())
        .await
        .unwrap()
        .unwrap();
    assert!(session_processes(pty.child_pid).unwrap().contains(&child));
    assert_eq!(
        pty.wait_within(Duration::ZERO).await.unwrap(),
        WaitOutcome::TimedOut
    );
    end_by_force(&mut pty, &mut reader).await;
    assert!(session_processes(pty.child_pid).unwrap().is_empty());
}

#[tokio::test]
async fn the_program_in_front_shows_its_arguments_variables_and_process_group() {
    const NAME: &str =
        "unix::tests::the_program_in_front_shows_its_arguments_variables_and_process_group";
    if env::var_os("KODOSI_TEST_HOME").is_some() {
        use std::io::Write as _;
        writeln!(std::io::stdout(), "PROBE-READY").unwrap();
        std::io::stdin().read_line(&mut String::new()).unwrap();
        return;
    }
    let line = format!(
        "KODOSI_TEST_HOME=/agent/home '{}' --exact {NAME} --test-threads=1 --nocapture\n",
        env::current_exe().unwrap().display()
    );
    let (mut pty, mut reader) = KodosiPty::spawn(Start {
        arguments: &["-i".to_owned()],
        ..start("/bin/sh")
    })
    .unwrap();
    type_line(&mut reader, line.as_bytes()).await;
    read_until(&mut reader, "PROBE-READY").await;
    let foreground = pty.foreground("KODOSI_TEST_HOME");
    assert_eq!(foreground.variable.as_deref(), Some("/agent/home"));
    assert_eq!(pty.foreground("KODOSI_TEST_MISSING").variable, None);
    assert_eq!(
        foreground.arguments[1..],
        ["--exact", NAME, "--test-threads=1", "--nocapture"]
    );
    let group = foreground.group.unwrap();
    assert_ne!(group, pty.child_pid);
    assert_eq!(process_group(group), Some(group));
    end_by_force(&mut pty, &mut reader).await;
}

#[test]
fn a_terminal_program_ends_on_signals_its_host_blocks_and_ignores() {
    use nix::sys::signal::{SigHandler, SigSet, signal};
    const NAME: &str =
        "unix::tests::a_terminal_program_ends_on_signals_its_host_blocks_and_ignores";
    const HOST: &str = "KODOSI_TEST_HOST_BLOCKS_SIGNALS";
    if env::var_os(HOST).is_none() {
        let output = std::process::Command::new(env::current_exe().unwrap())
            .args(["--exact", NAME, "--test-threads=1"])
            .env(HOST, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        return;
    }
    let signals = [Signal::SIGHUP, Signal::SIGINT, Signal::SIGTERM];
    SigSet::from_iter(signals).thread_block().unwrap();
    for host_signal in signals {
        unsafe { signal(host_signal, SigHandler::SigIgn) }.unwrap();
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            for stage in [
                ShutdownStage::Interrupt,
                ShutdownStage::Hangup,
                ShutdownStage::Terminate,
            ] {
                let arguments = ["-c", "echo ready; exec sleep 30"].map(str::to_owned);
                let (mut pty, mut reader) = KodosiPty::spawn(Start {
                    arguments: &arguments,
                    ..start("/bin/sh")
                })
                .unwrap();
                let mut output = Vec::new();
                while !String::from_utf8_lossy(&output).contains("ready") {
                    let mut bytes = [0; 256];
                    let count =
                        tokio::time::timeout(Duration::from_secs(5), reader.read(&mut bytes))
                            .await
                            .unwrap()
                            .unwrap();
                    assert!(count > 0, "{stage:?}");
                    output.extend_from_slice(&bytes[..count]);
                }
                pty.request_shutdown(stage).unwrap();
                assert_eq!(
                    pty.wait_within(Duration::from_secs(5)).await.unwrap(),
                    WaitOutcome::Reaped,
                    "{stage:?}"
                );
            }
        });
}
