//! Dosi's voice. Sentences go in, and their sound comes out in the same order, made on this device
//! or by Soniox.

use std::{
    collections::{HashSet, VecDeque},
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard, Once, PoisonError},
    time::{Duration, Instant},
};

use ptts::{
    checkpoint::{Checkpoint, ResolveOptions},
    loader::DEFAULT_VOICE_FILE,
    preprocess::Lang,
    synth::{DeviceKind, Quant, SpeechOptions},
};
use tokio::sync::{Notify, mpsc, watch};

use super::{Message, cue::Cue};
use crate::speech::{self, Client, Emotion, Input, Synthesis};

pub const RATE: u32 = 24_000;
const HELPERS: usize = 1;
const SILENCE: f32 = 0.003;
const PIECE: usize = RATE as usize / 100;
const LEAD: usize = 3 * PIECE;
const PAUSE: usize = 25 * PIECE;
const SLOW: f32 = 0.8;
const ENOUGH: usize = RATE as usize / 2;
const AHEAD: usize = RATE as usize / 10;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sound<'a> {
    Part { sentence: u64, samples: &'a [f32] },
    End { sentence: u64 },
    Hush,
}

/// Called from the voice's thread and from the runtime's, never at the same time for one wave.
pub type Speaker = Arc<dyn Fn(u64, Sound<'_>) + Send + Sync>;

pub(super) const CUE: u64 = u32::MAX as u64;
pub(super) const END_CUE: u64 = CUE - 1;
pub(super) const LINE: u64 = 0;

struct Order {
    wave: u64,
    sentence: u64,
    say: Say,
}

enum Say {
    Words {
        text: String,
        /// English if nothing else is known.
        language: Option<String>,
        emotion: Option<Emotion>,
    },
    Sound(&'static [f32]),
}

/// Cuts the silence around a sentence, which comes in parts.
#[derive(Default)]
struct Trim {
    started: bool,
    quiet: Vec<f32>,
    rest: Vec<f32>,
}

impl Trim {
    fn take(&mut self, samples: &[f32]) -> Vec<f32> {
        self.rest.extend_from_slice(samples);
        let whole = self.rest.len() - self.rest.len() % PIECE;
        let rest = self.rest.split_off(whole);
        let pieces = std::mem::replace(&mut self.rest, rest);
        let mut ready = Vec::new();
        for piece in pieces.chunks(PIECE) {
            self.piece(piece, &mut ready);
        }
        ready
    }

    fn end(mut self) -> Vec<f32> {
        let mut ready = Vec::new();
        let rest = std::mem::take(&mut self.rest);
        if !rest.is_empty() {
            self.piece(&rest, &mut ready);
        }
        if self.started {
            ready.extend_from_slice(&self.quiet[..self.quiet.len().min(PAUSE)]);
        }
        ready
    }

    fn piece(&mut self, piece: &[f32], ready: &mut Vec<f32>) {
        let power = piece.iter().map(|sample| sample * sample).sum::<f32>();
        let loud = (power / piece.len() as f32).sqrt() >= SILENCE;
        if !loud {
            self.quiet.extend_from_slice(piece);
            return;
        }
        let kept = if self.started {
            0
        } else {
            self.quiet.len().saturating_sub(LEAD)
        };
        ready.extend_from_slice(&self.quiet[kept..]);
        ready.extend_from_slice(piece);
        self.quiet.clear();
        self.started = true;
    }
}

/// Whether this device makes the sound faster than it plays. If not, a sentence waits until it is
/// whole.
#[derive(Default)]
struct Pace {
    slow: bool,
}

impl Pace {
    /// A sentence took `work`, and what came after its first part took `rest`.
    fn made(&mut self, samples: usize, work: Duration, rest: Option<(usize, Duration)>) {
        let long = |(samples, _): &(usize, Duration)| *samples >= ENOUGH;
        let whole = Some((samples, work)).filter(|_| self.slow);
        let Some((samples, work)) = rest.filter(long).or_else(|| whole.filter(long)) else {
            return;
        };
        let sound = samples as f32 / RATE as f32;
        let slow = work.as_secs_f32() > SLOW * sound;
        if slow && !self.slow {
            tracing::warn!(
                sound_seconds = sound,
                work_ms = work.as_millis(),
                "the voice of a talk makes its sound too slowly to play it part by part"
            );
        }
        self.slow = slow;
    }
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<Order>,
    /// The wave of the order whose sound is made now.
    active: Option<u64>,
    /// Which sound the device plays. It drops what it has of an earlier one.
    playback: u64,
    speech: Option<u64>,
    /// Sentences that broke off.
    incomplete: HashSet<u64>,
    /// The speech service knows that Dosi's voice sounds.
    echoing: bool,
    pulse: Option<u64>,
    closed: bool,
}

impl Queue {
    fn next(&mut self) -> Option<Order> {
        let order = self.pending.pop_front();
        self.active = order.as_ref().map(|order| order.wave);
        order
    }

    fn hush(&mut self) -> u64 {
        self.pulse = None;
        self.speech = None;
        self.incomplete.clear();
        self.playback += 1;
        self.playback
    }
}

struct Orders {
    speaker: Speaker,
    // Always lock `emit` before `queue` so speaker callbacks stay ordered with wave bumps.
    emit: Mutex<()>,
    queue: Mutex<Queue>,
    /// Counts how often the person stopped Dosi. Orders from before do not count any more.
    wave: watch::Sender<u64>,
    /// Wakes the thread of a voice on this device, or the task of one at Soniox.
    ready: Condvar,
    cloud: Option<Cloud>,
}

struct Cloud {
    ready: Notify,
    echo: mpsc::Sender<Input>,
}

impl Orders {
    fn new(speaker: Speaker, cloud: Option<Cloud>) -> Self {
        Self {
            speaker,
            emit: Mutex::default(),
            queue: Mutex::default(),
            wave: watch::Sender::new(0),
            ready: Condvar::new(),
            cloud,
        }
    }

    fn emit(&self) -> MutexGuard<'_, ()> {
        self.emit.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wave(&self) -> u64 {
        *self.wave.borrow()
    }

    fn wake(&self) {
        match &self.cloud {
            Some(cloud) => cloud.ready.notify_one(),
            None => self.ready.notify_one(),
        }
    }

    /// Waits for the next order. There is none once the voice is gone.
    fn wait(&self) -> Option<Order> {
        let mut queue = self.lock();
        queue.active = None;
        while queue.pending.is_empty() && !queue.closed {
            let woken = self.ready.wait(queue);
            queue = woken.unwrap_or_else(PoisonError::into_inner);
        }
        queue.next()
    }

    /// Plays a sound that is there already.
    fn play(&self, wave: u64, sentence: u64, samples: &[f32]) {
        (self.speaker)(wave, Sound::Part { sentence, samples });
        (self.speaker)(wave, Sound::End { sentence });
    }

    /// Drops what waits and what sounds.
    fn clear(&self, close: bool) -> u64 {
        let mut queue = self.lock();
        queue.pending.clear();
        queue.closed = close;
        self.wave.send_modify(|wave| *wave += 1);
        self.wake();
        self.end_segment(&mut queue);
        queue.hush()
    }

    fn end_segment(&self, queue: &mut Queue) {
        if std::mem::take(&mut queue.echoing) {
            self.echo(String::new(), true);
        }
    }

    /// Tells the speech service what the microphone hears of Dosi's voice.
    fn echo(&self, text: String, end: bool) -> bool {
        let cloud = self.cloud.as_ref();
        cloud.is_some_and(|cloud| cloud.echo.try_send(Input::Agent { text, end }).is_ok())
    }
}

/// An order whose sound the device gets now.
struct Playing<'a> {
    orders: &'a Orders,
    order: &'a Order,
    /// Where it sounds, once it began.
    wave: Option<u64>,
}

impl<'a> Playing<'a> {
    const fn new(orders: &'a Orders, order: &'a Order) -> Self {
        Self {
            orders,
            order,
            wave: None,
        }
    }

    fn current(&self) -> bool {
        self.order.wave == self.orders.wave()
    }

    /// The next part of the sound, with the words in it as far as they are known.
    fn part(&mut self, samples: &[f32], words: String) {
        let _emit = self.orders.emit();
        if samples.is_empty() || !self.current() {
            return;
        }
        let wave = match self.wave {
            Some(wave) => wave,
            None => self.begin(),
        };
        if !words.is_empty() && self.orders.echo(words, false) {
            self.orders.lock().echoing = true;
        }
        let sentence = self.order.sentence;
        (self.orders.speaker)(wave, Sound::Part { sentence, samples });
    }

    /// Speech cuts off the sound that plays while the person waits.
    fn begin(&mut self) -> u64 {
        let mut queue = self.orders.lock();
        let waited = queue.pulse.is_some();
        if waited {
            queue.hush();
        }
        if matches!(self.order.say, Say::Words { .. }) {
            queue.speech = Some(self.order.sentence);
        }
        let wave = queue.playback;
        drop(queue);
        if waited {
            (self.orders.speaker)(wave, Sound::Hush);
        }
        self.wave = Some(wave);
        wave
    }

    fn end(self, incomplete: bool) {
        let _emit = self.orders.emit();
        if !self.current() {
            return;
        }
        let sentence = self.order.sentence;
        let mut queue = self.orders.lock();
        // The device still has audio queued. Retire this sentence only on its playback callback.
        if incomplete {
            queue.incomplete.insert(sentence);
        }
        let wave = self.wave.unwrap_or(queue.playback);
        drop(queue);
        (self.orders.speaker)(wave, Sound::End { sentence });
    }
}

pub(super) struct Voice {
    orders: Arc<Orders>,
}

impl Voice {
    pub(super) fn start(
        models: &Path,
        speaker: Speaker,
        messages: mpsc::UnboundedSender<Message>,
    ) -> Self {
        let orders = Arc::new(Orders::new(speaker, None));
        let (models, made, told) = (models.to_owned(), Arc::clone(&orders), messages.clone());
        let thread = std::thread::Builder::new()
            .name("kodosi-voice".to_owned())
            .spawn(move || {
                if let Err(error) = speak(&models, &made, &told) {
                    drop(told.send(Message::broken(error)));
                }
            });
        if let Err(error) = thread {
            drop(messages.send(Message::broken(error)));
        }
        Self { orders }
    }

    pub(super) fn soniox(
        speaker: Speaker,
        client: Client,
        echo: mpsc::Sender<Input>,
        messages: mpsc::UnboundedSender<Message>,
    ) -> Self {
        let cloud = Cloud {
            ready: Notify::new(),
            echo,
        };
        let orders = Arc::new(Orders::new(speaker, Some(cloud)));
        let made = Arc::clone(&orders);
        tokio::spawn(async move {
            if let Err(error) = generate(&client, &made).await {
                drop(messages.send(Message::Failed(error.text())));
            }
        });
        Self { orders }
    }

    pub(super) fn say(
        &self,
        sentence: u64,
        text: String,
        language: Option<String>,
        emotion: Option<Emotion>,
    ) {
        let words = Say::Words {
            text,
            language,
            emotion,
        };
        self.order(sentence, words);
    }

    pub(super) fn cue(&self, cue: Cue) {
        let sentence = if cue == Cue::Ended { END_CUE } else { CUE };
        self.order(sentence, Say::Sound(cue.sound()));
    }

    fn order(&self, sentence: u64, say: Say) {
        let _emit = self.orders.emit();
        let mut queue = self.orders.lock();
        let wave = self.orders.wave();
        // A cue does not wait for the voice if no words are before it.
        if let Say::Sound(samples) = say
            && queue.active != Some(wave)
            && queue.pending.is_empty()
        {
            let wave = queue.playback;
            drop(queue);
            return self.orders.play(wave, sentence, samples);
        }
        queue.pending.push_back(Order {
            wave,
            sentence,
            say,
        });
        self.orders.wake();
    }

    /// Plays the sound for a person who waits, unless words sound.
    pub(super) fn pulse(&self, sentence: u64) {
        let _emit = self.orders.emit();
        let mut queue = self.orders.lock();
        if queue.speech.is_some() || queue.pulse.is_some() {
            return;
        }
        queue.pulse = Some(sentence);
        let wave = queue.playback;
        drop(queue);
        self.orders.play(wave, sentence, Cue::Working.sound());
    }

    pub(super) fn stop_pulse(&self, sentence: u64) {
        let _emit = self.orders.emit();
        let mut queue = self.orders.lock();
        if queue.pulse == Some(sentence) {
            let wave = queue.hush();
            drop(queue);
            (self.orders.speaker)(wave, Sound::Hush);
        }
    }

    /// The device played a sentence to its end. Says whether that was all of it.
    pub(super) fn played(&self, sentence: u64) -> bool {
        let mut queue = self.orders.lock();
        if queue.speech.take_if(|id| *id == sentence).is_some() && sentence == LINE {
            self.orders.end_segment(&mut queue);
        }
        queue.pulse.take_if(|id| *id == sentence);
        !queue.incomplete.remove(&sentence)
    }

    pub(super) fn end_segment(&self) {
        self.orders.end_segment(&mut self.orders.lock());
    }

    pub(super) fn hush(&self) {
        let _emit = self.orders.emit();
        (self.orders.speaker)(self.orders.clear(false), Sound::Hush);
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        let _emit = self.orders.emit();
        self.orders.clear(true);
    }
}

/// The voice at Soniox.
async fn generate(client: &Client, orders: &Orders) -> crate::Result<()> {
    let cloud = orders.cloud.as_ref().ok_or(crate::Error::Stopped)?;
    let mut stopped = orders.wave.subscribe();
    let mut socket = tokio::select! {
        biased;
        _ = stopped.changed() => None,
        connected = Synthesis::connect(client) => connected.ok(),
    };
    loop {
        let (order, closed) = {
            let mut queue = orders.lock();
            (queue.next(), queue.closed)
        };
        if closed {
            break;
        }
        let Some(order) = order else {
            let lost = async {
                match &mut socket {
                    Some(voice) => while voice.idle().await {},
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = cloud.ready.notified() => {}
                () = lost => socket = None,
            }
            continue;
        };
        stopped.mark_unchanged();
        let mut playing = Playing::new(orders, &order);
        if !playing.current() {
            continue;
        }
        let (text, language, emotion) = match &order.say {
            Say::Words {
                text,
                language,
                emotion,
            } => (text, language.as_deref().unwrap_or("en"), *emotion),
            Say::Sound(samples) => {
                playing.part(samples, String::new());
                playing.end(false);
                continue;
            }
        };
        let saying = async {
            if socket.is_none() {
                socket = Some(Synthesis::connect(client).await?);
            }
            let voice = socket.as_mut().ok_or(crate::Error::Stopped)?;
            speech::speak(voice, text, language, true, emotion, |audio, words| {
                let samples = audio
                    .chunks_exact(2)
                    .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.)
                    .collect::<Vec<_>>();
                playing.part(&samples, words);
                Ok(())
            })
            .await
        };
        let said = tokio::select! {
            biased;
            _ = stopped.changed() => None,
            said = saying => Some(said),
        };
        match said {
            Some(Ok(())) => playing.end(false),
            Some(Err(error)) => {
                let lost = socket.as_ref().is_some_and(Synthesis::disconnected);
                if playing.wave.is_none() || !lost {
                    return Err(error);
                }
                socket = None;
                playing.end(true);
            }
            None => {
                if let Some(voice) = &mut socket
                    && voice.cancel().await.is_err()
                {
                    socket = None;
                }
            }
        }
    }
    if let Some(voice) = &mut socket {
        voice.close().await;
    }
    Ok(())
}

/// The voice on this device.
fn speak(
    models: &Path,
    orders: &Orders,
    messages: &mpsc::UnboundedSender<Message>,
) -> ptts::Result<()> {
    static THREADS: Once = Once::new();
    THREADS.call_once(|| {
        xn::threadpool::start_pool_with(
            xn::threadpool::PoolConfig {
                workers: HELPERS,
                spin_budget: Some(0),
            },
            |work| {
                let helper = std::thread::Builder::new()
                    .name("kodosi-voice-helper".to_owned())
                    .spawn(work);
                if let Err(error) = helper {
                    tracing::warn!(%error, "the voice of a talk got no helper thread");
                }
            },
        );
    });
    let checkpoint = Checkpoint::resolve(
        models,
        ResolveOptions {
            quant: Quant::Q80,
            weights: None,
        },
    )?;
    let voice = checkpoint
        .builder(Lang::En)
        .device(DeviceKind::Cpu)
        .add_voice("default", models.join(DEFAULT_VOICE_FILE))
        .build()?;
    let session = voice.session_default(&SpeechOptions::default())?;
    let mut pace = Pace::default();
    while let Some(order) = orders.wait() {
        let mut playing = Playing::new(orders, &order);
        if !playing.current() {
            continue;
        }
        let said = match &order.say {
            Say::Sound(samples) => {
                playing.part(samples, String::new());
                Ok(())
            }
            Say::Words { text, .. } => session
                .stream(text)
                .and_then(|parts| say(parts, &mut pace, &mut playing)),
        };
        if let Err(error) = &said {
            tracing::warn!(%error, "the voice of a talk could not say a whole sentence");
        }
        if said.is_ok() || playing.wave.is_some() {
            playing.end(said.is_err());
        } else if playing.current() {
            drop(messages.send(Message::Unsaid(order.sentence)));
        }
    }
    Ok(())
}

/// Plays a sentence while its parts are made or, if this device is too slow for that, at once.
fn say(
    parts: impl Iterator<Item = ptts::Result<Vec<f32>>>,
    pace: &mut Pace,
    playing: &mut Playing<'_>,
) -> ptts::Result<()> {
    let began = Instant::now();
    let mut trim = Trim::default();
    let mut held = Some(Vec::new());
    let mut made = 0;
    let mut first = None;
    for part in parts {
        let samples = part?;
        if !playing.current() {
            return Ok(());
        }
        made += samples.len();
        first.get_or_insert_with(|| (Instant::now(), made));
        let ready = trim.take(&samples);
        let Some(sound) = &mut held else {
            playing.part(&ready, String::new());
            continue;
        };
        sound.extend(ready);
        if !pace.slow && sound.len() >= AHEAD {
            playing.part(sound, String::new());
            held = None;
        }
    }
    let mut sound = held.unwrap_or_default();
    sound.extend(trim.end());
    playing.part(&sound, String::new());
    let rest = first.map(|(at, had)| (made - had, at.elapsed()));
    pace.made(made, began.elapsed(), rest);
    Ok(())
}

#[cfg(test)]
#[test]
fn nothing_of_an_answer_sounds_after_a_hush_and_a_sound_of_waiting_never_cuts_it() {
    let played = Arc::new(Mutex::new(Vec::new()));
    let output = Arc::clone(&played);
    let voice = Voice {
        orders: Arc::new(Orders::new(
            Arc::new(move |wave, sound| {
                output.lock().unwrap().push(match sound {
                    Sound::Part { sentence, .. } => (wave, Some(sentence)),
                    Sound::End { .. } => return,
                    Sound::Hush => (wave, None),
                });
            }),
            None,
        )),
    };
    let sounds = || std::mem::take(&mut *played.lock().unwrap());
    for sentence in 1..=3 {
        voice.say(sentence, "Words.".into(), None, None);
    }
    let first = voice.orders.wait().unwrap();
    let mut first = Playing::new(&voice.orders, &first);
    voice.pulse(9);
    first.part(&[1.], String::new());
    voice.pulse(10);
    first.part(&[1.], String::new());
    assert_eq!(
        sounds(),
        [(0, Some(9)), (1, None), (1, Some(1)), (1, Some(1))]
    );
    let second = voice.orders.wait().unwrap();
    voice.hush();
    voice.cue(Cue::Ended);
    first.part(&[1.], String::new());
    Playing::new(&voice.orders, &second).part(&[1.], String::new());
    assert_eq!(sounds(), [(2, None), (2, Some(END_CUE))]);
    assert!(voice.orders.lock().pending.is_empty());
}
