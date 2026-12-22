use std::io;

use rustix::termios::{self, OptionalActions, Termios};
use tokio::signal::unix::{Signal, SignalKind, signal};

pub struct RawMode {
    original: Termios,
}

impl RawMode {
    pub fn enter() -> io::Result<Self> {
        let original = termios::tcgetattr(io::stdin())?;
        let mut raw = original.clone();
        raw.make_raw();
        termios::tcsetattr(io::stdin(), OptionalActions::Now, &raw)?;
        Ok(Self { original })
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = termios::tcsetattr(io::stdin(), OptionalActions::Now, &self.original);
    }
}

pub fn size() -> io::Result<(u16, u16)> {
    let size = termios::tcgetwinsize(io::stdout())?;
    Ok((size.ws_col, size.ws_row))
}

pub struct Resizes(Signal);

impl Resizes {
    pub fn new() -> io::Result<Self> {
        signal(SignalKind::window_change()).map(Self)
    }

    pub async fn changed(&mut self) -> io::Result<(u16, u16)> {
        if self.0.recv().await.is_none() {
            return Err(io::Error::other("resize notifications stopped"));
        }
        size()
    }
}
