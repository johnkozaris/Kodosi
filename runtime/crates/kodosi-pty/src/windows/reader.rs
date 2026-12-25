//! What a program on Windows writes into its terminal, and what it reads from there. The pipes of a
//! console block, so each of them has a thread.

use std::{
    io::{self, PipeReader, PipeWriter, Read as _, Write as _},
    sync::mpsc as std_mpsc,
};

use tokio::sync::{mpsc, oneshot};

use crate::Transfer;

const READ_BYTES: usize = 64 * 1024;
const THREAD_STACK: usize = 64 * 1024;

#[derive(Debug)]
struct Write {
    bytes: Vec<u8>,
    done: Option<oneshot::Sender<io::Result<usize>>>,
}

/// What goes into a terminal, one write after the other.
#[derive(Debug, Clone)]
pub(super) struct Input(std_mpsc::Sender<Write>);

impl Input {
    pub(super) fn new(mut pipe: PipeWriter) -> io::Result<Self> {
        let (sender, writes) = std_mpsc::channel::<Write>();
        spawn("kodosi-pty-input", move || {
            for write in writes {
                let result = pipe.write_all(&write.bytes).map(|()| write.bytes.len());
                let failed = result.is_err();
                if let Some(done) = write.done {
                    drop(done.send(result));
                }
                if failed {
                    break;
                }
            }
        })?;
        Ok(Self(sender))
    }

    /// Control-C, for the program in front.
    pub(super) fn interrupt(&self) {
        drop(self.0.send(Write {
            bytes: vec![0x03],
            done: None,
        }));
    }

    fn write(&self, bytes: &[u8]) -> Option<oneshot::Receiver<io::Result<usize>>> {
        let (done, written) = oneshot::channel();
        let write = Write {
            bytes: bytes.to_vec(),
            done: Some(done),
        };
        self.0.send(write).is_ok().then_some(written)
    }
}

#[derive(Debug)]
pub struct PtyReader {
    output: mpsc::Receiver<io::Result<Vec<u8>>>,
    chunk: Vec<u8>,
    offset: usize,
    input: Input,
    in_flight: Option<oneshot::Receiver<io::Result<usize>>>,
}

impl PtyReader {
    pub(super) fn new(mut pipe: PipeReader, input: Input) -> io::Result<Self> {
        let (sender, output) = mpsc::channel(8);
        spawn("kodosi-pty-output", move || {
            let mut buffer = vec![0u8; READ_BYTES];
            loop {
                let item = pipe.read(&mut buffer).map(|count| buffer[..count].to_vec());
                let last = !matches!(&item, Ok(bytes) if !bytes.is_empty());
                if sender.blocking_send(item).is_err() || last {
                    break;
                }
            }
        })?;
        Ok(Self {
            output,
            chunk: Vec::new(),
            offset: 0,
            input,
            in_flight: None,
        })
    }

    pub const fn write_in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    pub async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.offset < self.chunk.len() {
            return Ok(self.copy(buf));
        }
        let chunk = self.output.recv().await;
        self.receive(chunk, buf)
    }

    /// A console hands a write over in one piece.
    pub async fn read_rest(&mut self, _buf: &mut [u8], filled: usize) -> usize {
        filled
    }

    pub async fn transfer(
        &mut self,
        read: &mut [u8],
        write: Option<&[u8]>,
    ) -> io::Result<Transfer> {
        if self.in_flight.is_none()
            && let Some(bytes) = write.filter(|bytes| !bytes.is_empty())
        {
            self.in_flight = self.input.write(bytes);
        }
        if self.offset < self.chunk.len() {
            return Ok(Transfer::Read(self.copy(read)));
        }
        let in_flight = &mut self.in_flight;
        let written = async {
            match in_flight {
                Some(written) => written.await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            written = written => {
                self.in_flight = None;
                Ok(match written {
                    Ok(Ok(count)) => Transfer::Wrote(count),
                    Ok(Err(_)) | Err(_) => Transfer::Read(0),
                })
            }
            chunk = self.output.recv() => self.receive(chunk, read).map(Transfer::Read),
        }
    }

    fn receive(&mut self, chunk: Option<io::Result<Vec<u8>>>, buf: &mut [u8]) -> io::Result<usize> {
        match chunk {
            Some(Ok(chunk)) => {
                self.chunk = chunk;
                self.offset = 0;
                Ok(self.copy(buf))
            }
            Some(Err(error)) => Err(error),
            None => Ok(0),
        }
    }

    fn copy(&mut self, buf: &mut [u8]) -> usize {
        let count = buf.len().min(self.chunk.len() - self.offset);
        buf[..count].copy_from_slice(&self.chunk[self.offset..self.offset + count]);
        self.offset += count;
        count
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .stack_size(THREAD_STACK)
        .spawn(work)?;
    Ok(())
}
