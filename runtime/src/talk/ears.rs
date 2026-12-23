//! What the microphone of a talk hears: when a voice speaks and, without a speech service, whether
//! the person is done.

use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use tokio::sync::mpsc::{self, UnboundedSender};
use tract_onnx::prelude::*;

use super::{
    Message,
    cloud::Mic,
    mel::{self, Mel},
};

const VOICE_MODEL: &str = "silero_vad_16k_op15.onnx";
const TURN_MODEL: &str = "smart-turn-v3.2-gpu.onnx";

const CHUNK: usize = 512;
const CONTEXT: usize = 64;
const MEMORY: usize = 128;
const VOICE: f32 = 0.5;
const NO_VOICE: f32 = 0.35;
const CHUNKS_TO_START: u32 = 4;
const CHUNKS_TO_STOP: u32 = 7;
pub(super) const STOPS_AFTER: Duration =
    Duration::from_millis(CHUNKS_TO_STOP as u64 * CHUNK as u64 * 1_000 / mel::RATE as u64);
const CHUNKS_TO_JUDGE: u32 = 22;
const LEAD: usize = mel::RATE / 5 + CHUNKS_TO_START as usize * CHUNK;
const FINISHED: f32 = 0.5;
const WAITING: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Heard {
    Ready,
    Voice(bool),
    /// Whether the person is done, as it sounds.
    Finished(bool),
}

struct Sound {
    new_words: bool,
    samples: Vec<f32>,
}

#[derive(Clone)]
pub(crate) struct Microphone {
    sound: mpsc::Sender<Sound>,
    new_words: Arc<AtomicBool>,
    stream: Option<Mic>,
}

impl Microphone {
    pub(crate) fn hear(&self, samples: &[f32]) {
        if let Some(stream) = &self.stream
            && !samples.is_empty()
        {
            stream.send(samples);
        }
        let Ok(slot) = self.sound.try_reserve() else {
            return;
        };
        slot.send(Sound {
            new_words: self.new_words.swap(false, Ordering::AcqRel),
            samples: samples.to_vec(),
        });
    }
}

pub(super) struct Ears {
    microphone: Microphone,
}

impl Ears {
    /// With a `stream` to a speech service, that one says when the person is done.
    pub(super) fn start(
        models: &Path,
        stream: Option<Mic>,
        messages: UnboundedSender<Message>,
    ) -> Self {
        let (sound, waiting) = mpsc::channel(WAITING);
        let judges = stream.is_none();
        let (models, told) = (models.to_owned(), messages.clone());
        let thread = std::thread::Builder::new()
            .name("kodosi-ears".to_owned())
            .spawn(move || {
                if let Err(error) = listen(&models, waiting, &told, judges) {
                    drop(told.send(Message::broken(format!("{error:#}"))));
                }
            });
        if let Err(error) = thread {
            drop(messages.send(Message::broken(error)));
        }
        Self {
            microphone: Microphone {
                sound,
                new_words: Arc::default(),
                stream,
            },
        }
    }

    pub(super) fn microphone(&self) -> Microphone {
        self.microphone.clone()
    }

    /// What comes now belongs to the next message.
    pub(super) fn new_words(&self) {
        self.microphone.new_words.store(true, Ordering::Release);
        self.microphone.hear(&[]);
    }
}

type Model = Arc<TypedRunnableModel>;

fn load_voice(models: &Path) -> TractResult<Model> {
    onnx()
        .model_for_path(models.join(VOICE_MODEL))?
        .with_input_fact(0, f32::fact([1, CONTEXT + CHUNK]).into())?
        .with_input_fact(1, f32::fact([2, 1, MEMORY]).into())?
        .with_input_fact(2, i64::fact([0_usize; 0]).into())?
        .into_optimized()?
        .into_runnable()
}

fn load_turn(models: &Path) -> TractResult<Model> {
    // tract cannot read the shape names in the turn model's file.
    onnx()
        .with_ignore_output_shapes(true)
        .with_ignore_value_info(true)
        .model_for_path(models.join(TURN_MODEL))?
        .with_input_fact(0, f32::fact([1, mel::BANDS, mel::FRAMES]).into())?
        .into_optimized()?
        .into_runnable()
}

fn first(output: &TValue) -> TractResult<f32> {
    output
        .try_as_plain_ram()?
        .as_slice::<f32>()?
        .first()
        .copied()
        .ok_or_else(|| TractError::msg("a model gave no number"))
}

/// Judges on a thread of its own whether the person is done. Only the newest question counts.
struct Judge {
    questions: std::sync::mpsc::Sender<(u64, Vec<f32>)>,
    newest: Arc<AtomicU64>,
}

impl Judge {
    fn start(models: &Path, messages: &UnboundedSender<Message>) -> TractResult<Self> {
        let turn = load_turn(models)?;
        let (questions, asked) = std::sync::mpsc::channel::<(u64, Vec<f32>)>();
        let newest = Arc::new(AtomicU64::new(0));
        let (latest, messages) = (Arc::clone(&newest), messages.clone());
        std::thread::Builder::new()
            .name("kodosi-turn".to_owned())
            .spawn(move || {
                let mel = Mel::new();
                let counts = |question| latest.load(Ordering::Acquire) == question;
                for (question, said) in asked {
                    if !counts(question) {
                        continue;
                    }
                    let picture = mel.picture(&said);
                    let chance = Tensor::from_shape(&[1, mel::BANDS, mel::FRAMES], &picture)
                        .and_then(|picture| turn.run(tvec!(picture.into())))
                        .and_then(|output| first(&output[0]));
                    if counts(question) {
                        drop(messages.send(match chance {
                            Ok(chance) => Message::Heard(Heard::Finished(chance >= FINISHED)),
                            Err(error) => Message::broken(format!("{error:#}")),
                        }));
                    }
                }
            })
            .map_err(|error| TractError::msg(format!("the turn judge got no thread: {error}")))?;
        Ok(Self { questions, newest })
    }

    /// The person speaks again, so no earlier question counts.
    fn forget(&self) -> u64 {
        self.newest.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn ask(&self, said: Vec<f32>) {
        drop(self.questions.send((self.forget(), said)));
    }
}

impl Drop for Judge {
    fn drop(&mut self) {
        self.forget();
    }
}

/// The sound of the message that the person says now.
struct Recent {
    judge: Judge,
    samples: VecDeque<f32>,
    /// How much of the end belongs to the message, and to the voice that speaks now.
    words: usize,
    voiced: usize,
    /// Chunks since the voice stopped, until the judge is asked.
    quiet: Option<u32>,
}

impl Recent {
    fn new(judge: Judge) -> Self {
        Self {
            judge,
            samples: VecDeque::with_capacity(mel::SAMPLES),
            words: 0,
            voiced: 0,
            quiet: None,
        }
    }

    fn new_words(&mut self, speaks: bool) {
        self.words = if speaks { self.voiced } else { 0 };
        self.quiet = None;
        self.judge.forget();
    }

    fn hear(&mut self, samples: &[f32], speaks: bool) {
        let expired = (self.samples.len() + CHUNK).saturating_sub(mel::SAMPLES);
        self.samples.drain(..expired);
        self.samples.extend(samples);
        if self.words > 0 {
            self.words = (self.words + CHUNK).min(mel::SAMPLES);
        }
        if speaks {
            self.voiced = (self.voiced + CHUNK).min(mel::SAMPLES);
        }
    }

    fn voice(&mut self, speaks: bool) {
        if !speaks {
            self.quiet = Some(CHUNKS_TO_STOP);
            return;
        }
        self.quiet = None;
        self.judge.forget();
        self.voiced = LEAD.min(self.samples.len());
        if self.words == 0 {
            self.words = self.voiced;
        }
    }

    /// One more chunk without a change. `still` says that no voice begins in it.
    fn wait(&mut self, still: bool) {
        let Some(chunks) = &mut self.quiet else {
            return;
        };
        *chunks += 1;
        if *chunks >= CHUNKS_TO_JUDGE && still {
            self.quiet = None;
            let before = self.samples.len() - self.words;
            self.judge
                .ask(self.samples.iter().skip(before).copied().collect());
        }
    }
}

fn listen(
    models: &Path,
    mut waiting: mpsc::Receiver<Sound>,
    messages: &UnboundedSender<Message>,
    judges: bool,
) -> TractResult<()> {
    let heard = |heard| drop(messages.send(Message::Heard(heard)));
    let mut voice = load_voice(models)?.spawn()?;
    let judge = judges.then(|| Judge::start(models, messages)).transpose()?;
    let mut recent = judge.map(Recent::new);
    heard(Heard::Ready);
    let rate = tensor0(i64::try_from(mel::RATE)?);
    let mut memory = Tensor::zero::<f32>(&[2, 1, MEMORY])?;
    let mut input = vec![0.0_f32; CONTEXT + CHUNK];
    let mut pending: Vec<f32> = Vec::new();
    // `run` counts the chunks that say the opposite of `speaks`.
    let (mut speaks, mut run) = (false, 0_u32);
    while let Some(sound) = waiting.blocking_recv() {
        if let Some(recent) = recent.as_mut().filter(|_| sound.new_words) {
            recent.new_words(speaks);
        }
        pending.extend(sound.samples);
        let (chunks, _) = pending.as_chunks::<CHUNK>();
        for samples in chunks {
            input.copy_within(CHUNK.., 0);
            input[CONTEXT..].copy_from_slice(samples);
            if let Some(recent) = &mut recent {
                recent.hear(samples, speaks);
            }
            let mut answer = voice.run(tvec!(
                Tensor::from_shape(&[1, CONTEXT + CHUNK], &input)?.into(),
                memory.into(),
                rate.clone().into()
            ))?;
            let chance = first(&answer[0])?;
            memory = answer.remove(1).into_tensor();
            let changes = if speaks {
                chance < NO_VOICE
            } else {
                chance >= VOICE
            };
            run = if changes { run + 1 } else { 0 };
            let enough = if speaks {
                CHUNKS_TO_STOP
            } else {
                CHUNKS_TO_START
            };
            if run >= enough {
                (speaks, run) = (!speaks, 0);
                if let Some(recent) = &mut recent {
                    recent.voice(speaks);
                }
                heard(Heard::Voice(speaks));
            } else if let Some(recent) = &mut recent {
                recent.wait(run == 0);
            }
        }
        pending.drain(..chunks.len() * CHUNK);
    }
    Ok(())
}
