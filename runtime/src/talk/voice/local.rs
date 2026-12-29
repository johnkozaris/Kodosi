//! The voice that this device makes itself.

use std::{
    path::Path,
    sync::Once,
    time::{Duration, Instant},
};

use ptts::{
    checkpoint::{Checkpoint, ResolveOptions},
    loader::DEFAULT_VOICE_FILE,
    preprocess::Lang,
    synth::{DeviceKind, Quant, SpeechOptions},
};
use tokio::sync::mpsc;

use super::{Message, Orders, Playing, RATE, Say};

const HELPERS: usize = 1;
const SILENCE: f32 = 0.003;
const PIECE: usize = RATE as usize / 100;
const LEAD: usize = 3 * PIECE;
const PAUSE: usize = 25 * PIECE;
const SLOW: f32 = 0.8;
const ENOUGH: usize = RATE as usize / 2;
const AHEAD: usize = RATE as usize / 10;

pub(super) fn speak(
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
    let mut sound = Vec::with_capacity(AHEAD);
    let mut made = 0;
    let mut first = None;
    for part in parts {
        let samples = part?;
        if !playing.current() {
            return Ok(());
        }
        made += samples.len();
        first.get_or_insert_with(|| (Instant::now(), made));
        trim.take(&samples, &mut sound);
        if !pace.slow && (playing.wave.is_some() || sound.len() >= AHEAD) {
            playing.part(&sound, String::new());
            sound.clear();
        }
    }
    trim.end(&mut sound);
    playing.part(&sound, String::new());
    let rest = first.map(|(at, had)| (made - had, at.elapsed()));
    pace.made(made, began.elapsed(), rest);
    Ok(())
}

/// Cuts the silence around a sentence, which comes in parts.
#[derive(Default)]
struct Trim {
    started: bool,
    quiet: Vec<f32>,
    rest: Vec<f32>,
}

impl Trim {
    fn take(&mut self, mut samples: &[f32], ready: &mut Vec<f32>) {
        // Only a piece that crosses two chunks needs a copy.
        if !self.rest.is_empty() {
            let missing = PIECE - self.rest.len();
            let Some((head, tail)) = samples.split_at_checked(missing) else {
                self.rest.extend_from_slice(samples);
                return;
            };
            let mut piece = std::mem::take(&mut self.rest);
            piece.extend_from_slice(head);
            self.piece(&piece, ready);
            piece.clear();
            self.rest = piece;
            samples = tail;
        }
        let (pieces, tail) = samples.as_chunks::<PIECE>();
        for piece in pieces {
            self.piece(piece, ready);
        }
        self.rest.extend_from_slice(tail);
    }

    fn end(mut self, ready: &mut Vec<f32>) {
        let rest = std::mem::take(&mut self.rest);
        if !rest.is_empty() {
            self.piece(&rest, ready);
        }
        if self.started {
            ready.extend_from_slice(&self.quiet[..self.quiet.len().min(PAUSE)]);
        }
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
