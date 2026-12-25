//! What a program on Unix writes into its terminal, and what it reads from there.

use std::{io, os::fd::OwnedFd, time::Duration};

use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use tokio::io::{Interest, Ready, unix::AsyncFd};

use crate::Transfer;

const REST_OF_WRITE: Duration = Duration::from_millis(4);

#[derive(Debug)]
pub struct PtyReader {
    pub(super) fd: AsyncFd<OwnedFd>,
}

impl PtyReader {
    pub(super) fn new(fd: OwnedFd) -> io::Result<Self> {
        fcntl_setfl(&fd, fcntl_getfl(&fd)? | OFlags::NONBLOCK)?;
        // SAFETY: AsyncFd owns this descriptor exclusively until deregistration.
        Ok(Self {
            fd: unsafe { AsyncFd::register(fd) }?,
        })
    }

    pub const fn write_in_flight(&self) -> bool {
        false
    }

    pub async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let mut guard = self.fd.readable().await?;
            match guard.try_io(|inner| Ok(rustix::io::read(inner.get_ref(), &mut *buf)?)) {
                Ok(Ok(bytes_read)) => return Ok(bytes_read),
                Ok(Err(error)) => return Err(error),
                Err(_would_block) => continue,
            }
        }
    }

    /// The system hands a long write over in pieces. Takes the pieces that follow at once, so that one
    /// write of a program shows in one step.
    #[cfg(target_os = "macos")]
    pub async fn read_rest(&mut self, buf: &mut [u8], mut filled: usize) -> usize {
        const PIECE: usize = 1024;
        if filled < PIECE || filled >= buf.len() {
            return filled;
        }
        let start = std::time::Instant::now();
        let mut retries = 0;
        while filled < buf.len() && start.elapsed() < REST_OF_WRITE {
            match rustix::io::read(self.fd.get_ref(), &mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => {
                    filled += n;
                    if n < PIECE {
                        break;
                    }
                    retries = 0;
                }
                Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) if retries < 32 => {
                    retries += 1;
                }
                Err(_) => break,
            }
        }
        filled
    }

    /// The system hands a long write over in pieces. Takes the pieces that follow at once, so that one
    /// write of a program shows in one step.
    #[cfg(not(target_os = "macos"))]
    pub async fn read_rest(&mut self, buf: &mut [u8], mut filled: usize) -> usize {
        const PIECE: usize = 4095;
        const NEXT_PIECE: Duration = Duration::from_millis(1);
        if filled < PIECE || filled >= buf.len() {
            return filled;
        }
        let rest = async {
            while let Ok(Ok(count)) =
                tokio::time::timeout(NEXT_PIECE, self.read(&mut buf[filled..])).await
            {
                filled += count;
                if count < PIECE || filled == buf.len() {
                    break;
                }
            }
        };
        drop(tokio::time::timeout(REST_OF_WRITE, rest).await);
        filled
    }

    pub async fn transfer(
        &mut self,
        read: &mut [u8],
        write: Option<&[u8]>,
    ) -> io::Result<Transfer> {
        let interest = if write.is_some() {
            Interest::READABLE | Interest::WRITABLE
        } else {
            Interest::READABLE
        };
        loop {
            let mut guard = self.fd.ready(interest).await?;
            let ready = guard.ready();
            if let Some(bytes) = write
                && ready.is_writable()
            {
                match rustix::io::write(guard.get_inner(), bytes) {
                    Ok(0) | Err(rustix::io::Errno::AGAIN) => {
                        guard.clear_ready_matching(Ready::WRITABLE);
                    }
                    Ok(count) => return Ok(Transfer::Wrote(count)),
                    Err(rustix::io::Errno::INTR) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            if ready.is_readable() {
                match rustix::io::read(guard.get_inner(), &mut *read) {
                    Ok(count) => return Ok(Transfer::Read(count)),
                    Err(rustix::io::Errno::AGAIN) => guard.clear_ready_matching(Ready::READABLE),
                    Err(rustix::io::Errno::INTR) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
}
