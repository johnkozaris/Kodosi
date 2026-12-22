//! Chromium's DevTools for the host alone. They run over a pipe inside this process and a second private link.
//! A debugging port would let every program of every user on the computer drive the browser.

use std::{
    io::{self, BufRead as _, BufReader, Read, Write},
    mem,
    sync::OnceLock,
    thread,
};

use futures_util::{SinkExt as _, StreamExt as _};
use shared_browser::link::{Address, MOST_DEVTOOLS, ToEngine};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{Message, protocol::WebSocketConfig};

const ANSWERS_WAITING: usize = 64;

/// Chromium reads the numbers of its two ends from this switch on Windows. Elsewhere it takes 3 and 4.
static ENDS: OnceLock<String> = OnceLock::new();

pub(crate) struct Pipe {
    commands: Box<dyn Write + Send>,
    answers: Box<dyn Read + Send>,
}

pub(crate) fn switches() -> impl Iterator<Item = (&'static str, Option<&'static str>)> {
    let ends = ENDS
        .get()
        .map(|ends| ("remote-debugging-io-pipes", Some(ends.as_str())));
    std::iter::once(("remote-debugging-pipe", None)).chain(ends)
}

/// Call it first in the process of the browser: nothing else may have the descriptors 3 and 4 yet.
#[cfg(unix)]
pub(crate) fn open() -> io::Result<Pipe> {
    use std::os::{
        fd::{AsRawFd as _, FromRawFd as _, OwnedFd},
        unix::net::UnixStream,
    };

    let clear_of = |end: UnixStream| {
        // SAFETY: `end` is an open descriptor, and the copy belongs to nobody else.
        let copy = unsafe { libc::fcntl(end.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 5) };
        if copy < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `copy` was just made and is owned here.
        Ok(unsafe { OwnedFd::from_raw_fd(copy) })
    };
    // Chromium ends a session with `shutdown`, which needs sockets.
    let (commands, read) = UnixStream::pair()?;
    let (answers, write) = UnixStream::pair()?;
    let commands = clear_of(commands)?;
    let answers = clear_of(answers)?;
    let read = clear_of(read)?;
    let write = clear_of(write)?;
    for (end, number) in [(&read, 3), (&write, 4)] {
        // SAFETY: `end` is open. The browser has not started, so nothing in this process uses `number`.
        if unsafe { libc::dup2(end.as_raw_fd(), number) } < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `number` was just opened.
        unsafe { libc::fcntl(number, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    Ok(Pipe {
        commands: Box::new(UnixStream::from(commands)),
        answers: Box::new(UnixStream::from(answers)),
    })
}

#[cfg(windows)]
pub(crate) fn open() -> io::Result<Pipe> {
    use std::os::windows::io::IntoRawHandle as _;

    let (read, commands) = io::pipe()?;
    let (answers, write) = io::pipe()?;
    // Chromium owns its two ends from here on.
    let ends = format!(
        "{},{}",
        read.into_raw_handle() as usize,
        write.into_raw_handle() as usize
    );
    drop(ENDS.set(ends));
    Ok(Pipe {
        commands: Box::new(commands),
        answers: Box::new(answers),
    })
}

/// Passes DevTools between the pipe and the host. The browser ends with either of them.
pub(crate) fn connect(address: Address, pipe: Pipe) {
    let Pipe { commands, answers } = pipe;
    let (told, telling) = mpsc::channel(ANSWERS_WAITING);
    let listening = thread::Builder::new()
        .name("kodosi-devtools-answers".to_owned())
        .spawn(move || listen(answers, &told));
    let carrying = thread::Builder::new()
        .name("kodosi-devtools".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            if let Ok(runtime) = runtime {
                runtime.block_on(carry(address, commands, telling));
            }
            crate::engine::post(ToEngine::Quit);
        });
    if listening.is_err() || carrying.is_err() {
        crate::engine::post(ToEngine::Quit);
    }
}

fn listen(answers: Box<dyn Read + Send>, told: &mpsc::Sender<String>) {
    let mut answers = BufReader::new(answers);
    let mut answer = Vec::new();
    while answers
        .read_until(0, &mut answer)
        .is_ok_and(|read| read > 0)
    {
        answer.pop();
        if let Ok(answer) = String::from_utf8(mem::take(&mut answer))
            && told.blocking_send(answer).is_err()
        {
            return;
        }
    }
}

async fn carry(
    address: Address,
    mut commands: Box<dyn Write + Send>,
    mut answers: mpsc::Receiver<String>,
) {
    let url = format!("ws://127.0.0.1:{}{}", address.port, address.devtools_path());
    let config = WebSocketConfig::default()
        .max_message_size(Some(MOST_DEVTOOLS))
        .max_frame_size(Some(MOST_DEVTOOLS));
    let connected = tokio_tungstenite::connect_async_with_config(url, Some(config), true).await;
    let Ok((mut host, _)) = connected else {
        return;
    };
    loop {
        tokio::select! {
            command = host.next() => match command {
                Some(Ok(Message::Text(command))) => {
                    let mut command = command.as_bytes().to_vec();
                    command.push(0);
                    if commands.write_all(&command).is_err() {
                        return;
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
            answer = answers.recv() => {
                let Some(answer) = answer else { return };
                if host.send(Message::text(answer)).await.is_err() {
                    return;
                }
            }
        }
    }
}
