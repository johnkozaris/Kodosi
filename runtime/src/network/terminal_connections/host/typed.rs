//! What the viewers type. The session confirms it in the same order.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use futures_util::future::BoxFuture;
use tokio::{sync::watch, time::Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::Reply;
use crate::network::{Error, Result, invalid};

const UNCONFIRMED_INPUT: u64 = 256 * 1024;
const MOST_LINES: usize = 64;

/// How far the session has each line of typing. A viewer that comes back goes on from there.
#[derive(Default)]
pub(in super::super) struct Lines(std::sync::Mutex<HashMap<(String, Uuid), Line>>);

struct Line {
    has: watch::Sender<Free>,
    /// Ends the connection that carries it.
    carrier: CancellationToken,
}

/// How far the session has a line and since when, while no connection carries it.
type Free = Option<(u64, Instant)>;

impl Lines {
    /// Gives the line of a device to a new connection, as soon as the one before is done with it:
    /// it is sure which of its last words go in. Who goes on before that types them twice.
    async fn take(self: Arc<Self>, device: String, line: Uuid) -> Carried {
        let replaced = CancellationToken::new();
        let has = self.hand_over((device, line), replaced.clone());
        let mut free = has.subscribe();
        loop {
            let mut taken = None;
            has.send_if_modified(|has| {
                taken = has.take();
                taken.is_some()
            });
            match taken {
                Some((offset, _)) => return Carried::new(has, offset, replaced),
                None => drop(free.changed().await),
            }
        }
    }

    fn hand_over(&self, key: (String, Uuid), carrier: CancellationToken) -> watch::Sender<Free> {
        let mut lines = self.lock();
        if !lines.contains_key(&key) && lines.len() >= MOST_LINES {
            let free = lines
                .iter()
                .filter_map(|(key, line)| Some(((*line.has.borrow())?.1, key)));
            // A view that lost its connection just now is about to come back.
            let longest = free.min_by_key(|(since, _)| *since);
            if let Some(longest) = longest.map(|(_, key)| key.clone()) {
                lines.remove(&longest);
            }
        }
        let line = lines.entry(key).or_insert_with(|| Line {
            has: watch::Sender::new(Some((0, Instant::now()))),
            carrier: CancellationToken::new(),
        });
        std::mem::replace(&mut line.carrier, carrier).cancel();
        line.has.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(String, Uuid), Line>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// A line of typing for as long as one connection carries it.
struct Carried {
    has: watch::Sender<Free>,
    replaced: CancellationToken,
    offset: u64,
    confirmed: u64,
    answers: VecDeque<(u64, Reply)>,
}

impl Carried {
    fn new(has: watch::Sender<Free>, offset: u64, replaced: CancellationToken) -> Self {
        Self {
            has,
            replaced,
            offset,
            confirmed: offset,
            answers: VecDeque::new(),
        }
    }
}

/// How far the session has the line, once it took the next words. What follows words that it refused
/// does not count, whether it went in or not. Whoever stops waiting here can wait again.
async fn receipt(answers: &mut VecDeque<(u64, Reply)>) -> Option<u64> {
    let (_, answer) = answers.front_mut()?;
    if matches!(answer.await, Ok(Ok(_))) {
        answers.pop_front().map(|(end, _)| end)
    } else {
        answers.clear();
        None
    }
}

impl Drop for Carried {
    /// The session still takes the last words or refuses them. Then the line is free, and says how
    /// far the session has it.
    fn drop(&mut self) {
        let has = self.has.clone();
        let mut confirmed = self.confirmed;
        let mut answers = std::mem::take(&mut self.answers);
        tokio::spawn(async move {
            while let Some(end) = receipt(&mut answers).await {
                confirmed = end;
            }
            has.send_replace(Some((confirmed, Instant::now())));
        });
    }
}

/// What a connection hears about its line.
pub(super) enum LineNews {
    /// How far the session has it, now that this connection carries it.
    Has(u64),
    Confirmed(u64),
    /// Another connection wants to carry it.
    Replaced,
}

/// What the viewer of one connection types, on the line that it named.
pub(super) struct Typed {
    lines: Arc<Lines>,
    device: String,
    taking: Option<BoxFuture<'static, Carried>>,
    line: Option<Carried>,
    /// How far the session has the line, until the viewer heard it.
    untold: Option<u64>,
    at: Option<Instant>,
}

impl Typed {
    pub(super) fn new(lines: Arc<Lines>, device: String) -> Self {
        Self {
            lines,
            device,
            taking: None,
            line: None,
            untold: None,
            at: None,
        }
    }

    pub(super) fn carries(&mut self, line: Uuid) -> Result<()> {
        if self.taking.is_some() || self.line.is_some() {
            return Err(invalid("The viewer names a second line of typing."));
        }
        let lines = Arc::clone(&self.lines);
        self.taking = Some(Box::pin(lines.take(self.device.clone(), line)));
        Ok(())
    }

    async fn take(&mut self) {
        if let Some(taking) = &mut self.taking {
            let line = taking.await;
            self.taking = None;
            self.untold = Some(line.offset);
            self.line = Some(line);
        }
    }

    pub(super) async fn next(&mut self) -> Result<LineNews> {
        self.take().await;
        if let Some(offset) = self.untold.take() {
            return Ok(LineNews::Has(offset));
        }
        let Some(line) = &mut self.line else {
            return std::future::pending().await;
        };
        tokio::select! {
            biased;
            () = line.replaced.cancelled() => Ok(LineNews::Replaced),
            next = receipt(&mut line.answers), if !line.answers.is_empty() => {
                let Some(offset) = next else {
                    return Err(Error::Text(text!(
                        "The terminal did not accept input from this connection."
                    )));
                };
                line.confirmed = offset;
                Ok(LineNews::Confirmed(offset))
            }
        }
    }

    /// Whether the next input may start here.
    pub(super) async fn check(&mut self, offset: u64) -> Result<()> {
        self.take().await;
        let goes_on = self.line.as_ref().is_some_and(|line| {
            offset == line.offset && line.offset - line.confirmed <= UNCONFIRMED_INPUT
        });
        goes_on.ok_or_else(|| invalid("Terminal input is out of order."))
    }

    pub(super) fn sent(&mut self, length: u64, answer: Reply) {
        self.at = Some(Instant::now());
        if let Some(line) = &mut self.line {
            line.offset += length;
            line.answers.push_back((line.offset, answer));
        }
    }

    pub(super) fn is_going_on(&self) -> bool {
        self.at
            .is_some_and(|at| at.elapsed() < crate::terminal::TYPING)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Text;
    use serde_json::Value;
    use std::time::Duration;
    use tokio::sync::oneshot;

    #[tokio::test(start_paused = true)]
    async fn a_line_goes_on_where_the_session_has_it_and_only_one_connection_carries_it() {
        let (lines, id) = (Arc::new(Lines::default()), Uuid::now_v7());
        let connect = |device: &str| {
            let mut typed = Typed::new(Arc::clone(&lines), device.to_owned());
            typed.carries(id).unwrap();
            typed
        };
        async fn has(typed: &mut Typed) -> u64 {
            let Ok(LineNews::Has(offset)) = typed.next().await else {
                panic!("the connection has the line");
            };
            offset
        }
        let mut first = connect("laptop");
        assert_eq!(has(&mut first).await, 0);
        let (answers, taken): (Vec<_>, Vec<_>) = (0..3).map(|_| oneshot::channel()).unzip();
        for answer in taken {
            first.sent(4, answer);
        }
        let mut answers = answers.into_iter();
        let mut answer = |goes_in: bool| {
            let refused = Err(Text::plain("Its viewer left."));
            let result = if goes_in { Ok(Value::Null) } else { refused };
            answers.next().unwrap().send(result).unwrap();
        };
        answer(true);
        assert!(matches!(first.next().await, Ok(LineNews::Confirmed(4))));

        let mut next = connect("laptop");
        let next = tokio::spawn(async move { (has(&mut next).await, next) });
        assert!(matches!(first.next().await, Ok(LineNews::Replaced)));
        assert!(!next.is_finished(), "the last words can still go in");
        drop(first);
        answer(true);
        answer(false);
        let (offset, mut next) = next.await.unwrap();
        assert_eq!(offset, 8, "a refused word did not go in");
        assert_eq!(has(&mut connect("tablet")).await, 0);

        let (answer, taken) = oneshot::channel();
        next.sent(4, taken);
        drop(next);
        let mut last = connect("laptop");
        let early = tokio::time::timeout(Duration::from_mins(1), has(&mut last)).await;
        assert!(early.is_err(), "nobody knows yet whether they go in");
        answer.send(Ok(Value::Null)).unwrap();
        assert_eq!(has(&mut last).await, 12);

        // A later success cannot fill a gap, whether this connection heard the refusal or not.
        for heard in [false, true] {
            for result in [
                Err(Text::plain("The input queue is full.")),
                Ok(Value::Null),
            ] {
                let (answer, taken) = oneshot::channel();
                last.sent(1, taken);
                answer.send(result).unwrap();
            }
            if heard {
                assert!(last.next().await.is_err());
            }
            drop(last);
            last = connect("laptop");
            assert_eq!(has(&mut last).await, 12);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_line_of_a_view_that_was_just_here_is_not_forgotten_for_a_new_one() {
        let lines = Arc::new(Lines::default());
        let visit = async |line| {
            let mut typed = Typed::new(Arc::clone(&lines), "laptop".to_owned());
            typed.carries(line).unwrap();
            let Ok(LineNews::Has(offset)) = typed.next().await else {
                panic!("the connection has the line");
            };
            tokio::time::sleep(Duration::from_secs(1)).await;
            (offset, typed)
        };
        let open_all_day = Uuid::now_v7();
        let (_, mut typed) = visit(open_all_day).await;
        let (answer, taken) = oneshot::channel();
        typed.sent(4, taken);
        answer.send(Ok(Value::Null)).unwrap();
        for _ in 1..MOST_LINES {
            visit(Uuid::now_v7()).await;
        }
        drop(typed);
        tokio::time::sleep(Duration::from_secs(1)).await;
        visit(Uuid::now_v7()).await;
        assert_eq!(visit(open_all_day).await.0, 4);
    }
}
