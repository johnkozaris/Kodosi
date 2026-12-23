use std::{
    collections::HashMap,
    io,
    path::Path,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

use secret_service::{
    EncryptionType, Error, SearchItemsResult,
    blocking::{Item, SecretService},
};
use zeroize::{Zeroize as _, Zeroizing};

const OPENING: Duration = Duration::from_secs(10);
const CONTENT_TYPE: &str = "application/octet-stream";

type Wallet = Mutex<SecretService<'static>>;
static SECRET_SERVICE: Session<Wallet> = Session::new();

pub(super) fn available() -> bool {
    secret_service().is_ok()
}

fn secret_service() -> io::Result<Arc<Wallet>> {
    SECRET_SERVICE.get(OPENING, || {
        SecretService::connect(EncryptionType::Dh)
            .map(|service| Arc::new(Mutex::new(service)))
            .map_err(|error| io::Error::other(format!("Secret Service is unavailable: {error}")))
    })
}

pub(super) struct Store {
    service: String,
}

impl Store {
    pub(super) fn new(service: &str, _directory: &Path) -> Self {
        Self {
            service: service.to_owned(),
        }
    }

    fn attributes<'a>(&'a self, name: &'a str) -> HashMap<&'a str, &'a str> {
        HashMap::from([("service", self.service.as_str()), ("username", name)])
    }

    fn with_item<T>(
        &self,
        name: &str,
        what: &str,
        action: impl for<'a> FnOnce(&'a SecretService<'a>, Option<Item<'a>>) -> Result<T, Error>,
    ) -> io::Result<T> {
        let session = secret_service()?;
        let wallet = session.lock().map_err(|_| {
            SECRET_SERVICE.close(&session);
            io::Error::other("Secret Service session lock failed")
        })?;
        let failed = |error: Error| {
            if !matches!(error, Error::Locked | Error::NoResult | Error::Prompt) {
                SECRET_SERVICE.close(&session);
            }
            io::Error::other(format!("{what}: {error}"))
        };
        let found = wallet.search_items(self.attributes(name)).map_err(failed)?;
        let item = match unique_item(found, Item::unlock) {
            Ok(item) => item,
            Err(LookupError::Ambiguous) => {
                return Err(io::Error::other(format!(
                    "{what}: multiple credentials match"
                )));
            }
            Err(LookupError::Unlock(error)) => return Err(failed(error)),
        };
        action(&wallet, item).map_err(failed)
    }

    pub(super) fn load(&self, name: &str) -> io::Result<Option<Zeroizing<String>>> {
        self.with_item(name, "Secret Service is unavailable", |_, item| {
            item.map(|item| item.get_secret()).transpose()
        })?
        .map(|bytes| {
            String::from_utf8(bytes)
                .map(Zeroizing::new)
                .map_err(|error| {
                    error.into_bytes().zeroize();
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "The saved credential is not UTF-8",
                    )
                })
        })
        .transpose()
    }

    pub(super) fn store(&self, name: &str, value: &str) -> io::Result<()> {
        self.with_item(
            name,
            "Could not store the credential in Secret Service",
            |wallet, item| {
                if let Some(item) = item {
                    return item.set_secret(value.as_bytes(), CONTENT_TYPE);
                }
                let collection = wallet.get_default_collection()?;
                if collection.is_locked()? {
                    collection.unlock()?;
                }
                collection.create_item(
                    &format!("keyring:{name}@{}", self.service),
                    self.attributes(name),
                    value.as_bytes(),
                    true,
                    CONTENT_TYPE,
                )?;
                Ok(())
            },
        )
    }

    pub(super) fn delete(&self, name: &str) -> io::Result<()> {
        self.with_item(
            name,
            "Could not remove the credential from Secret Service",
            |_, item| item.map_or(Ok(()), |item| item.delete()),
        )
    }
}

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
enum LookupError<E> {
    Ambiguous,
    Unlock(E),
}

fn unique_item<T, E>(
    found: SearchItemsResult<T>,
    unlock: impl FnOnce(&T) -> Result<(), E>,
) -> Result<Option<T>, LookupError<E>> {
    let mut unlocked = found.unlocked.into_iter();
    let mut locked = found.locked.into_iter();
    match (
        unlocked.next(),
        unlocked.next(),
        locked.next(),
        locked.next(),
    ) {
        (None, _, None, _) => Ok(None),
        (Some(item), None, None, _) => Ok(Some(item)),
        (None, _, Some(item), None) => {
            unlock(&item).map_err(LookupError::Unlock)?;
            Ok(Some(item))
        }
        _ => Err(LookupError::Ambiguous),
    }
}

struct Session<T> {
    state: Mutex<State<T>>,
}

enum State<T> {
    Closed,
    Opening(mpsc::Receiver<io::Result<Arc<T>>>),
    Open(Arc<T>),
}

impl<T: Send + Sync + 'static> Session<T> {
    const fn new() -> Self {
        Self {
            state: Mutex::new(State::Closed),
        }
    }

    fn get(
        &self,
        wait: Duration,
        open: impl FnOnce() -> io::Result<Arc<T>> + Send + 'static,
    ) -> io::Result<Arc<T>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("Secret Service lock failed"))?;
        let opening = match std::mem::replace(&mut *state, State::Closed) {
            State::Open(session) => {
                *state = State::Open(Arc::clone(&session));
                return Ok(session);
            }
            State::Opening(opening) => opening,
            State::Closed => {
                let (answer, opening) = mpsc::sync_channel(1);
                thread::Builder::new()
                    .name("kodosi-secret-service".into())
                    .spawn(move || drop(answer.send(open())))?;
                opening
            }
        };
        let (next, session) = match opening.recv_timeout(wait) {
            Ok(Ok(session)) => (State::Open(Arc::clone(&session)), Ok(session)),
            Ok(Err(error)) => (State::Closed, Err(error)),
            Err(mpsc::RecvTimeoutError::Timeout) => (
                State::Opening(opening),
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Secret Service is unavailable: it did not answer in time",
                )),
            ),
            Err(mpsc::RecvTimeoutError::Disconnected) => (
                State::Closed,
                Err(io::Error::other(
                    "Secret Service is unavailable: its session did not open",
                )),
            ),
        };
        *state = next;
        drop(state);
        session
    }

    fn close(&self, failed: &Arc<T>) {
        if let Ok(mut state) = self.state.lock()
            && matches!(&*state, State::Open(session) if Arc::ptr_eq(session, failed))
        {
            *state = State::Closed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_credential_is_unlocked_only_when_it_is_the_only_one_that_matches() {
        let found = |unlocked: &[&'static str], locked: &[&'static str]| SearchItemsResult {
            unlocked: unlocked.to_vec(),
            locked: locked.to_vec(),
        };
        for (unlocked, locked) in [
            (&["open"][..], &["sealed"][..]),
            (&[], &["first", "second"]),
            (&["first", "second"], &[]),
        ] {
            let item = unique_item(found(unlocked, locked), |_| -> Result<(), ()> {
                unreachable!()
            });
            assert_eq!(item, Err(LookupError::Ambiguous));
        }
        let mut asked = Vec::new();
        let item = unique_item(found(&[], &["sealed"]), |item| -> Result<(), ()> {
            asked.push(*item);
            Ok(())
        });
        assert_eq!((item, asked), (Ok(Some("sealed")), vec!["sealed"]));
        let refused = unique_item(found(&[], &["sealed"]), |_| Err("dismissed"));
        assert_eq!(refused, Err(LookupError::Unlock("dismissed")));
    }
}
