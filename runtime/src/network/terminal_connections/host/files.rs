//! A file that a view sends to the session.

use super::*;
use crate::terminal::{MOST_FILE_BYTES, SentFile};

pub(super) type FileAnswer =
    std::pin::Pin<Box<dyn Future<Output = (FileOffer, std::result::Result<Taken, Text>)> + Send>>;

type FileMemory = tokio::sync::SemaphorePermit<'static>;

static FILE_MEMORY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4 * MOST_FILE_BYTES);

pub(super) enum Taken {
    Missing,
    Done(Option<String>),
}

impl Taken {
    fn of(answer: &Value) -> Self {
        if answer.get("missing") == Some(&Value::Bool(true)) {
            Self::Missing
        } else {
            Self::Done(answer.get("key").and_then(Value::as_str).map(str::to_owned))
        }
    }
}

pub(super) struct Receiving {
    offer: FileOffer,
    bytes: Vec<u8>,
    asked: tokio::time::Instant,
    memory: FileMemory,
}

impl<T: Transport> Stream<'_, T> {
    pub(super) async fn offered(&mut self, offer: FileOffer) -> Result<()> {
        let digest = crate::hex::hash_from_hex(&offer.sha256)
            .filter(|_| {
                offer.size <= MOST_FILE_BYTES as u64 && crate::terminal::is_file_name(&offer.name)
            })
            .ok_or_else(|| invalid("The file offer is not valid."))?;
        self.file = None;
        self.file_answer = None;
        self.file_arrival = None;
        if offer.to == FileUse::Dosi && self.terminal {
            return self
                .file_answered((offer, Err(Text::plain("Not a Dosi session."))))
                .await;
        }
        if offer.to != FileUse::Paste {
            return self.file_answered((offer, Ok(Taken::Missing))).await;
        }
        let known = HostFile::Known {
            name: offer.name.clone(),
            size: offer.size,
            digest,
        };
        self.hand_in(known, offer, None).await
    }

    pub(super) async fn part(&mut self, id: Uuid, offset: u64, bytes: &[u8]) -> Result<()> {
        let Some(receiving) = self
            .file
            .as_mut()
            .filter(|receiving| receiving.offer.id == id && offset == receiving.bytes.len() as u64)
        else {
            return Err(invalid("A file part arrived out of order."));
        };
        if offset + bytes.len() as u64 > receiving.offer.size {
            return Err(invalid("A file part exceeds its file."));
        }
        receiving.bytes.extend_from_slice(bytes);
        let received = receiving.bytes.len() as u64;
        self.file_arrival = Some(FileArrival {
            id,
            received,
            at: u64::try_from(receiving.asked.elapsed().as_micros()).unwrap_or(u64::MAX),
            step: FileStep::Receiving,
            message: None,
            key: None,
        });
        if received == receiving.offer.size
            && let Some(receiving) = self.file.take()
        {
            self.arrived(receiving).await?;
        }
        Ok(())
    }

    async fn arrived(&mut self, receiving: Receiving) -> Result<()> {
        let Receiving {
            offer,
            bytes,
            memory,
            ..
        } = receiving;
        let file = SentFile::new(Bytes::from(bytes), offer.name.clone())
            .ok()
            .filter(|file| file.sha256() == offer.sha256);
        let Some(file) = file else {
            let damaged = Err(text!("The file arrived damaged. Send it again."));
            self.file_answer = Some(Box::pin(std::future::ready((offer, damaged))));
            return Ok(());
        };
        self.hand_in(HostFile::Whole(file), offer, Some(memory))
            .await
    }

    /// Hands the session a file, or asks whether it has it. `memory` is kept until it answered.
    async fn hand_in(
        &mut self,
        file: HostFile,
        offer: FileOffer,
        memory: Option<FileMemory>,
    ) -> Result<()> {
        let whole = matches!(file, HostFile::Whole(_));
        let answer = ask(self.requests, |reply| HostRequest::File {
            connection_id: self.controller.connection,
            authorization: self.controller.authorization.clone(),
            file,
            to: offer.to,
            reply,
        })
        .await?;
        self.file_answer = Some(Box::pin(async move {
            let taken = match tokio::time::timeout(CONTROL_TIMEOUT, answer).await {
                Ok(Ok(Ok(answer))) => match Taken::of(&answer) {
                    Taken::Missing if whole => Err(not_taken()),
                    taken => Ok(taken),
                },
                Ok(Ok(Err(message))) => Err(message),
                _ => Err(not_taken()),
            };
            drop(memory);
            (offer, taken)
        }));
        Ok(())
    }

    pub(super) async fn file_answered(
        &mut self,
        (offer, answer): (FileOffer, std::result::Result<Taken, Text>),
    ) -> Result<()> {
        let (id, size) = (offer.id, offer.size);
        let arrival = move |step, message: Option<Text>, key: Option<String>| FileArrival {
            id,
            received: if step == FileStep::Done { size } else { 0 },
            at: 0,
            step,
            message,
            key,
        };
        let receipt = match answer {
            Ok(Taken::Done(key)) => arrival(FileStep::Done, None, key),
            Err(message) => arrival(FileStep::Refused, Some(message), None),
            Ok(Taken::Missing) => {
                let memory = u32::try_from(offer.size)
                    .ok()
                    .and_then(|size| FILE_MEMORY.try_acquire_many(size).ok());
                match memory {
                    Some(memory) => {
                        self.file = Some(Receiving {
                            bytes: Vec::with_capacity(
                                usize::try_from(offer.size).unwrap_or_default(),
                            ),
                            offer,
                            asked: tokio::time::Instant::now(),
                            memory,
                        });
                        if size == 0
                            && let Some(receiving) = self.file.take()
                        {
                            return self.arrived(receiving).await;
                        }
                        arrival(FileStep::Receiving, None, None)
                    }
                    None => arrival(
                        FileStep::Refused,
                        Some(text!(
                            "The other computer is receiving other files. Send it again in a moment."
                        )),
                        None,
                    ),
                }
            }
        };
        self.file_arrival = Some(receipt);
        Ok(())
    }
}

fn not_taken() -> Text {
    text!("The session did not take the file.")
}
