mod convert;
mod session;

use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
    thread::JoinHandle,
    time::Instant,
};

use objc2_core_foundation::{CFRetained, Type};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetIOSurface, CVPixelBufferGetWidth,
};
use objc2_io_surface::IOSurfaceRef;
use stream::{Codec, Encoded, Format, FrameKind, Pace, Region};

use self::{
    convert::Converter,
    session::{Coded, Session, Shape},
};
use crate::{
    Output, Picture, RETRY, Settings, detail,
    rate::{self, Choice, Rate, SETTLED, SHARP},
    retry_after,
};

const MOST_WAITING: usize = 2;

struct Buffer {
    picture: CFRetained<CVPixelBuffer>,
    region: Option<Region>,
    ticket: Option<detail::Ticket>,
}

// SAFETY: Core Video retains buffers atomically, and nothing writes a picture the encoder has.
unsafe impl Send for Buffer {}

pub(crate) struct Lease(CFRetained<IOSurfaceRef>);

impl Lease {
    fn new(surface: &IOSurfaceRef) -> Self {
        let retained = surface.retain();
        retained.increment_use_count();
        Self(retained)
    }
}

impl Clone for Lease {
    fn clone(&self) -> Self {
        Self::new(&self.0)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.0.decrement_use_count();
    }
}

#[derive(Clone)]
pub(crate) enum Original {
    Screen(CFRetained<CVPixelBuffer>),
    Browser(Lease),
}

// SAFETY: ScreenCaptureKit retains immutable pictures. The browser pool
// cannot reuse a surface until every lease releases its use count.
unsafe impl Send for Original {}

impl Original {
    pub(crate) fn surface(&self) -> Option<CFRetained<IOSurfaceRef>> {
        match self {
            Self::Screen(buffer) => CVPixelBufferGetIOSurface(Some(buffer)),
            Self::Browser(surface) => Some(surface.0.clone()),
        }
    }
}

enum Input {
    Ready(Buffer),
    Original(Original, Option<Region>, f64),
}

impl Buffer {
    fn size(&self) -> (usize, usize) {
        (
            CVPixelBufferGetWidth(&self.picture),
            CVPixelBufferGetHeight(&self.picture),
        )
    }
}

fn even_size(surface: &IOSurfaceRef) -> (usize, usize) {
    (surface.width() & !1, surface.height() & !1)
}

impl Input {
    fn size(&self) -> (usize, usize) {
        match self {
            Self::Ready(buffer) => buffer.size(),
            Self::Original(Original::Screen(buffer), ..) => (
                CVPixelBufferGetWidth(buffer) & !1,
                CVPixelBufferGetHeight(buffer) & !1,
            ),
            Self::Original(Original::Browser(surface), ..) => even_size(&surface.0),
        }
    }

    fn prepare(
        self,
        converter: &mut Option<Converter>,
        gate: &Gate,
        can_skip: bool,
    ) -> Result<Option<Buffer>, String> {
        let (width, height) = self.size();
        match self {
            Self::Ready(buffer) => Ok(Some(buffer)),
            Self::Original(original, region, changed) => objc2::rc::autoreleasepool(|_| {
                let surface = original.surface().ok_or("no capture surface")?;
                let previous = gate.detail().reference();
                let reference = previous
                    .as_ref()
                    .and_then(Original::surface)
                    .filter(|surface| even_size(surface) == (width, height));
                let converter = converter_for(converter)?;
                let tracking = converter.tracking();
                let (picture, mask) =
                    converter.capture(&surface, width, height, reference.as_deref())?;
                let layer = gate.detail();
                // A borrowed CEF picture has to be copied before its paint
                // callback returns. Do not replace that newer copy here.
                if matches!(gate.lock().picture, Some(Input::Ready(_))) {
                    return Ok(None);
                }
                if can_skip
                    && mask.is_some_and(|blocks| blocks.iter().all(|&v| v == 0))
                    && layer.unchanged((width, height), region, None)
                {
                    return Ok(None);
                }
                let ticket = if tracking && (reference.is_none() || mask.is_some()) {
                    layer.captured(original, (width, height), region, changed, mask)
                } else {
                    layer.capture(Picture::Surface(&surface), region, changed)
                };
                Ok(Some(Buffer {
                    picture,
                    region,
                    ticket,
                }))
            }),
        }
    }
}

fn converter_for(slot: &mut Option<Converter>) -> Result<&mut Converter, String> {
    if let Some(converter) = slot {
        return Ok(converter);
    }
    Ok(slot.insert(Converter::new()?))
}

pub fn prepare_bgra() {
    objc2::rc::autoreleasepool(|_| {
        drop(encodable());
        Converter::prepare();
    });
}

pub(crate) fn encodable() -> Vec<Codec> {
    static CODECS: OnceLock<Vec<Codec>> = OnceLock::new();
    CODECS
        .get_or_init(|| {
            let mut codecs = vec![Codec::H264];
            if Session::supports(Codec::Hevc) {
                codecs.push(Codec::Hevc);
            }
            codecs
        })
        .clone()
}

#[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Repair {
    #[default]
    None,
    Recover,
    Key,
}

struct Asked {
    number: usize,
    ticket: Option<detail::Ticket>,
    repair: Repair,
    region: Option<Region>,
    choice: Option<Choice>,
}

struct Slot {
    picture: Option<Input>,
    changed: f64,
    drawn_at: Instant,
    asked: VecDeque<Asked>,
    repair: Repair,
    held: Vec<u64>,
    format: Format,
    rate: Rate,
    retry_at: Option<Instant>,
    refusals: u32,
    failed: bool,
    stop: bool,
}

struct Gate {
    slot: Mutex<Slot>,
    detail: Mutex<detail::Layer>,
    ready: Condvar,
    output: Arc<dyn Output>,
    stills: bool,
}

impl Gate {
    fn detail(&self) -> MutexGuard<'_, detail::Layer> {
        self.detail.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<R>(&self, change: impl FnOnce(&mut Slot) -> R) -> R {
        let result = change(&mut self.lock());
        self.ready.notify_one();
        result
    }

    fn fail(&self, problem: String) {
        let first = !std::mem::replace(&mut self.lock().failed, true);
        if first {
            self.output.failed(problem);
        }
    }

    fn failed_submission(&self, choice: Option<Choice>, problem: String) {
        if let Some(choice) = choice {
            self.change(|slot| slot.rate.coded(choice, 0, Instant::now()));
        }
        self.fail(problem);
    }

    fn encoded(
        &self,
        marker: usize,
        status: i32,
        dropped: bool,
        sample: Option<Coded>,
        codec: Codec,
    ) {
        let Some(asked) = self.answered(marker, sample.is_some()) else {
            return;
        };
        let sent = sample.map(|coded| {
            let size = coded.data.len();
            let kind = if coded.key {
                FrameKind::Key
            } else if asked.repair == Repair::Recover {
                FrameKind::Anchor
            } else {
                FrameKind::Delta
            };
            let taken = detail::emit(
                asked.ticket.as_ref(),
                self.output.as_ref(),
                Encoded {
                    codec,
                    detail: None,
                    kind,
                    mark: coded.mark,
                    region: asked.region,
                    data: coded.data,
                },
            );
            (taken, size)
        });
        let mut slot = self.lock();
        let now = Instant::now();
        if let Some(choice) = asked.choice {
            let carried = sent.filter(|(taken, _)| *taken).map_or(0, |(_, size)| size);
            slot.rate.coded(choice, carried, now);
        }
        match sent {
            Some((false, _)) => {
                slot.refusals += 1;
                slot.repair = Repair::Key;
                slot.retry_at = Some(now + retry_after(slot.refusals));
            }
            None if status != 0 => {
                slot.repair = slot.repair.max(asked.repair);
                drop(slot);
                self.fail(format!("the encoder failed: {status}"));
                self.ready.notify_one();
                return;
            }
            None => {
                let repair = if dropped { asked.repair } else { Repair::Key };
                slot.repair = slot.repair.max(repair);
                slot.retry_at = Some(now + RETRY);
            }
            Some((true, _)) => slot.refusals = 0,
        }
        drop(slot);
        self.ready.notify_one();
    }

    fn answered(&self, number: usize, produced: bool) -> Option<Asked> {
        let mut guard = self.lock();
        let slot = &mut *guard;
        let at = slot.asked.iter().position(|asked| asked.number == number)?;
        if !produced {
            return slot.asked.remove(at);
        }
        for skipped in slot.asked.drain(..at) {
            if let Some(choice) = skipped.choice {
                slot.rate.coded(choice, 0, Instant::now());
            }
        }
        slot.asked.pop_front()
    }
}

pub(crate) struct Encoder {
    gate: Arc<Gate>,
    converter: Option<Converter>,
    worker: Option<JoinHandle<()>>,
}

impl Encoder {
    pub(crate) fn new(settings: Settings, output: Arc<dyn Output>) -> Self {
        Self::start(settings, output, false)
    }

    pub(super) fn start(settings: Settings, output: Arc<dyn Output>, stills: bool) -> Self {
        let now = Instant::now();
        let gate = Arc::new(Gate {
            detail: Mutex::new(detail::Layer::new(settings, output.clone())),
            slot: Mutex::new(Slot {
                picture: None,
                changed: 0.0,
                drawn_at: now,
                asked: VecDeque::new(),
                repair: Repair::Key,
                held: Vec::new(),
                format: settings.format,
                rate: Rate::new(settings.bitrate, settings.pace, now),
                retry_at: None,
                refusals: 0,
                failed: false,
                stop: false,
            }),
            ready: Condvar::new(),
            output,
            stills,
        });
        let working = Arc::clone(&gate);
        let worker = std::thread::Builder::new()
            .name("kodosi-encoder".to_owned())
            .spawn(move || work(&working))
            .ok();
        Self {
            gate,
            converter: None,
            worker,
        }
    }

    pub(crate) fn encode(&mut self, picture: Picture<'_>, region: Option<Region>, changed: f64) {
        match objc2::rc::autoreleasepool(|_| self.input(picture, region, changed)) {
            Ok(Some(mut input)) => {
                let layer = matches!(input, Input::Ready(_)).then(|| self.gate.detail());
                if let (Some(layer), Input::Ready(buffer)) = (&layer, &mut input) {
                    buffer.ticket = layer.capture(picture, region, changed);
                }
                drop(self.gate.change(|slot| {
                    slot.changed = (slot.changed + changed).min(1.0);
                    slot.drawn_at = Instant::now();
                    slot.retry_at = None;
                    slot.picture.replace(input)
                }));
            }
            Ok(None) => {}
            Err(problem) => self.gate.fail(problem),
        }
    }

    fn input(
        &mut self,
        source: Picture<'_>,
        region: Option<Region>,
        changed: f64,
    ) -> Result<Option<Input>, String> {
        let picture = match source {
            Picture::Nv12(buffer) => buffer.retain(),
            Picture::Captured(buffer) => {
                if CVPixelBufferGetWidth(buffer) < 2 || CVPixelBufferGetHeight(buffer) < 2 {
                    return Ok(None);
                }
                return Ok(Some(Input::Original(
                    Original::Screen(buffer.retain()),
                    region,
                    changed,
                )));
            }
            Picture::Surface(surface) | Picture::Pooled(surface) => {
                let (width, height) = even_size(surface);
                if width < 2 || height < 2 {
                    return Ok(None);
                }
                if matches!(source, Picture::Pooled(_)) {
                    return Ok(Some(Input::Original(
                        Original::Browser(Lease::new(surface)),
                        region,
                        changed,
                    )));
                }
                converter_for(&mut self.converter)?.surface(surface, width, height)?
            }
            Picture::Pixels {
                bgra,
                width,
                height,
            } => {
                let (even_width, even_height) = (width & !1, height & !1);
                if even_width < 2 || even_height < 2 {
                    return Ok(None);
                }
                converter_for(&mut self.converter)?.pixels(
                    bgra,
                    even_width,
                    even_height,
                    width * 4,
                )?
            }
        };
        Ok(Some(Input::Ready(Buffer {
            picture,
            region,
            ticket: None,
        })))
    }

    pub(crate) fn want_key(&self) {
        self.gate.change(|slot| slot.repair = Repair::Key);
    }

    pub(crate) fn recover(&self) {
        self.gate
            .change(|slot| slot.repair = slot.repair.max(Repair::Recover));
    }

    pub(crate) fn held(&self, marks: &[u64]) {
        self.gate.change(|slot| slot.held.extend_from_slice(marks));
    }

    pub(crate) fn set_bitrate(&mut self, bitrate: u32) {
        self.gate.detail().set_bitrate(bitrate);
        self.gate
            .change(|slot| slot.rate.set_bitrate(bitrate, Instant::now()));
    }

    pub(crate) fn set_pace(&self, pace: Pace) {
        self.gate.change(|slot| slot.rate.set_pace(pace));
    }

    pub(crate) fn set_format(&mut self, format: Format) {
        self.gate
            .detail()
            .enable(format.detail && !self.gate.stills);
        self.gate.change(|slot| {
            slot.format = format;
            slot.repair = Repair::Key;
        });
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        self.gate.change(|slot| slot.stop = true);
        if let Some(worker) = self.worker.take() {
            drop(worker.join());
        }
    }
}

enum Making {
    New,
    Repair,
    Pass,
}

struct Submission {
    picture: Option<Input>,
    restart: bool,
    repair: Repair,
    held: Vec<u64>,
    format: Format,
    choice: Option<Choice>,
    sharp: bool,
}

fn next(gate: &Gate, last: Option<&Buffer>, shape: Option<Shape>) -> Option<Submission> {
    let mut slot = gate.lock();
    loop {
        if slot.stop {
            return None;
        }
        let now = Instant::now();
        let wake = if slot.asked.len() < MOST_WAITING {
            match plan(&mut slot, gate.stills, last, shape, now) {
                Ok(submission) => return Some(submission),
                Err(wake) => wake,
            }
        } else {
            None
        };
        slot = match wake {
            Some(at) => {
                gate.ready
                    .wait_timeout(slot, at.saturating_duration_since(now))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
            None => gate
                .ready
                .wait(slot)
                .unwrap_or_else(PoisonError::into_inner),
        };
    }
}

fn plan(
    slot: &mut Slot,
    stills: bool,
    last: Option<&Buffer>,
    shape: Option<Shape>,
    now: Instant,
) -> Result<Submission, Option<Instant>> {
    let retry_due = slot.retry_at.is_some_and(|at| at <= now);
    let repair_due = retry_due || (slot.retry_at.is_none() && slot.repair != Repair::None);
    let ((width, height), making) = match (&slot.picture, last) {
        (Some(picture), _) => (picture.size(), Making::New),
        (None, Some(last)) if repair_due => (last.size(), Making::Repair),
        (None, Some(last)) if !stills && slot.retry_at.is_none() => (last.size(), Making::Pass),
        _ => return Err(slot.retry_at.filter(|at| *at > now)),
    };
    let restart = shape != Some((width, height, slot.format));
    let repair = if stills || restart || (slot.repair == Repair::Recover && !slot.format.anchors) {
        Repair::Key
    } else {
        slot.repair
    };
    let pixels = rate::pixels(width, height);
    let sharp = slot.rate.sharp();
    let choice = match making {
        _ if stills => None,
        Making::New => Some(
            slot.rate
                .picture(slot.changed, repair != Repair::None, pixels, now)
                .map_err(Some)?,
        ),
        Making::Repair => Some(
            slot.rate
                .repair(repair != Repair::None, pixels, now)
                .map_err(Some)?,
        ),
        Making::Pass => {
            let settled = slot.drawn_at + SETTLED;
            if slot.rate.sharp() {
                return Err(None);
            }
            if now < settled {
                return Err(Some(settled));
            }
            Some(slot.rate.pass(pixels, now).ok_or(None)?.map_err(Some)?)
        }
    };
    if slot.picture.is_some() {
        slot.changed = 0.0;
    }
    if retry_due {
        slot.retry_at = None;
    }
    slot.repair = Repair::None;
    Ok(Submission {
        picture: slot.picture.take(),
        restart,
        repair,
        held: std::mem::take(&mut slot.held),
        format: slot.format,
        choice,
        sharp,
    })
}

fn work(gate: &Arc<Gate>) {
    let started = Instant::now();
    let mut session: Option<Session> = None;
    let mut last: Option<Buffer> = None;
    let mut converter = None;
    let mut submitted: usize = 0;
    while let Some(submission) = next(gate, last.as_ref(), session.as_ref().map(Session::shape)) {
        if let Some(input) = submission.picture {
            let can_skip =
                submission.sharp && submission.repair == Repair::None && submission.held.is_empty();
            match input.prepare(&mut converter, gate, can_skip) {
                Ok(Some(buffer)) => last = Some(buffer),
                Ok(None) => {
                    gate.change(|slot| {
                        if let Some(choice) = submission.choice {
                            slot.rate.skipped(choice, submission.sharp, Instant::now());
                        }
                        slot.repair = slot.repair.max(submission.repair);
                        slot.held.extend(submission.held);
                    });
                    continue;
                }
                Err(problem) => {
                    gate.failed_submission(submission.choice, problem);
                    continue;
                }
            }
        }
        let Some(buffer) = &last else {
            continue;
        };
        let picture = &buffer.picture;
        if submission.restart {
            session = None;
            let (width, height) = buffer.size();
            match Session::start(width, height, submission.format, gate) {
                Ok(started) => session = Some(started),
                Err(problem) => {
                    gate.failed_submission(submission.choice, problem);
                    continue;
                }
            }
        }
        let Some(session) = &session else {
            continue;
        };
        let quantizer = submission
            .choice
            .as_ref()
            .map_or(SHARP, |choice| choice.quantizer);
        submitted = submitted.wrapping_add(1);
        gate.change(|slot| {
            slot.asked.push_back(Asked {
                number: submitted,
                ticket: buffer.ticket.clone(),
                repair: submission.repair,
                region: buffer.region,
                choice: submission.choice,
            });
        });
        let (status, dropped) = session.encode(
            picture,
            started.elapsed(),
            submission.repair,
            &submission.held,
            quantizer,
            submitted,
        );
        if status != 0 || dropped {
            // VideoToolbox can also call us before encode returns.
            // Completing by number makes a second notification harmless.
            gate.encoded(submitted, status, dropped, None, submission.format.codec);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Arc, mpsc},
        time::Duration,
    };

    use stream::{Codec, Encoded, Format, FrameKind, Pace};

    use super::Encoder;
    use crate::{Output, Picture, Settings};

    const WIDTH: usize = 320;
    const HEIGHT: usize = 240;

    impl Output for mpsc::Sender<Encoded> {
        fn frame(&self, frame: Encoded) -> bool {
            self.send(frame).is_ok()
        }

        fn failed(&self, problem: String) {
            panic!("{problem}");
        }
    }

    fn picture(shift: usize) -> Vec<u8> {
        (0..WIDTH * HEIGHT)
            .flat_map(|at| {
                let (x, y) = (
                    (at % WIDTH + shift).to_le_bytes()[0],
                    (at / WIDTH).to_le_bytes()[0],
                );
                [x, y, x ^ y, 255]
            })
            .collect()
    }

    fn units(data: &[u8], codec: Codec) -> Vec<u8> {
        data.windows(5)
            .filter(|window| window[..4] == [0, 0, 0, 1])
            .map(|window| match codec {
                Codec::H264 => window[4] & 0x1f,
                Codec::Hevc => (window[4] >> 1) & 0x3f,
            })
            .collect()
    }

    fn encode(format: Format, pictures: usize) -> Vec<Encoded> {
        let (output, frames) = mpsc::channel();
        let settings = Settings {
            format,
            bitrate: 4_000_000,
            pace: Pace::Acting,
        };
        let mut encoder = Encoder::new(settings, Arc::new(output));
        (0..pictures)
            .map(|index| {
                encoder.encode(
                    Picture::Pixels {
                        bgra: &picture(index * 8),
                        width: WIDTH,
                        height: HEIGHT,
                    },
                    None,
                    1.0,
                );
                frames.recv_timeout(Duration::from_secs(3)).unwrap()
            })
            .collect()
    }

    #[test]
    fn each_codec_starts_with_a_keyframe_that_carries_its_parameter_sets() {
        for (codec, sets, key, delta) in [
            (Codec::H264, &[7, 8][..], 5, 1),
            (Codec::Hevc, &[32, 33, 34][..], 19, 1),
        ] {
            let format = Format {
                codec,
                anchors: false,
                detail: false,
            };
            let frames = encode(format, 3);
            let first = units(&frames[0].data, codec);
            assert_eq!(frames[0].kind, FrameKind::Key, "{codec:?}");
            assert!(
                sets.iter().all(|set| first.contains(set)),
                "{codec:?}: {first:?}"
            );
            assert!(
                first.contains(&key) || first.contains(&20),
                "{codec:?}: {first:?}"
            );
            for frame in &frames[1..] {
                assert_eq!(frame.kind, FrameKind::Delta, "{codec:?}");
                assert!(units(&frame.data, codec).contains(&delta), "{codec:?}");
            }
        }
    }
}
