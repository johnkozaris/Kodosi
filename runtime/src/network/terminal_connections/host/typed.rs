//! What the viewers type. The session confirms it in the same order.

use super::*;

const UNCONFIRMED_INPUT: u64 = 256 * 1024;
/// How long the last words of a connection may take to go in, once it is gone.
const SETTLING: Duration = Duration::from_secs(5);
const MOST_LINES: usize = 64;

/// How far the session has each line of typing. A viewer that comes back goes on from there.
#[derive(Default)]
pub(in super::super) struct Lines(std::sync::Mutex<HashMap<(String, Uuid), Line>>);

struct Line {
    /// How far the session has it, while no connection carries it.
    has: watch::Sender<Option<u64>>,
    /// Ends the connection that carries it.
    carrier: CancellationToken,
    since: Instant,
}

impl Lines {
    /// Gives the line of a device to a new connection, as soon as the one before is done with it.
    async fn take(self: Arc<Self>, device: String, line: Uuid) -> Carried {
        let key = (device, line);
        let replaced = CancellationToken::new();
        let has = self.hand_over(key.clone(), replaced.clone());
        let mut free = has.subscribe();
        let offset = tokio::time::timeout(SETTLING, async {
            loop {
                let mut offset = None;
                has.send_if_modified(|has| {
                    offset = has.take();
                    offset.is_some()
                });
                match offset {
                    Some(offset) => return offset,
                    None => drop(free.changed().await),
                }
            }
        });
        if let Ok(offset) = offset.await {
            return Carried::new(has, offset, replaced);
        }
        // Nobody can say what became of the last words, so the line starts over.
        self.lock().remove(&key);
        let has = self.hand_over(key, replaced.clone());
        has.send_replace(None);
        Carried::new(has, 0, replaced)
    }

    fn hand_over(
        &self,
        key: (String, Uuid),
        carrier: CancellationToken,
    ) -> watch::Sender<Option<u64>> {
        let mut lines = self.lock();
        if !lines.contains_key(&key) && lines.len() >= MOST_LINES {
            let idle = lines.iter().filter(|(_, line)| line.has.borrow().is_some());
            let oldest = idle.min_by_key(|(_, line)| line.since);
            if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                lines.remove(&oldest);
            }
        }
        let line = lines.entry(key).or_insert_with(|| Line {
            has: watch::Sender::new(Some(0)),
            carrier: CancellationToken::new(),
            since: Instant::now(),
        });
        line.since = Instant::now();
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
    has: watch::Sender<Option<u64>>,
    replaced: CancellationToken,
    offset: u64,
    confirmed: u64,
    answers: FuturesOrdered<BoxFuture<'static, (u64, bool)>>,
}

impl Carried {
    fn new(has: watch::Sender<Option<u64>>, offset: u64, replaced: CancellationToken) -> Self {
        Self {
            has,
            replaced,
            offset,
            confirmed: offset,
            answers: FuturesOrdered::new(),
        }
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
            while let Some((end, true)) = answers.next().await {
                confirmed = end;
            }
            has.send_replace(Some(confirmed));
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
            Some((offset, went_in)) = line.answers.next() => {
                if !went_in {
                    return Err(Error::Text(text!(
                        "The terminal did not accept input from this connection."
                    )));
                }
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
            let end = line.offset;
            line.answers.push_back(Box::pin(
                async move { (end, matches!(answer.await, Ok(Ok(_)))) },
            ));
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

        let (_stuck, answer) = oneshot::channel();
        next.sent(4, answer);
        drop(next);
        let unsure = has(&mut connect("laptop")).await;
        assert_eq!(unsure, 0, "nobody knows what became of the last words");
    }
}
