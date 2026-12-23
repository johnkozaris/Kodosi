use std::num::NonZeroU32;

use bytes::Bytes;
use opus1::{Application, Bitrate, Channels, OpusDecoder, OpusEncoder, SampleRate};

use super::{FRAMES, MAX_BYTES, Packet, SAMPLES};

pub struct Encoder(OpusEncoder);

impl Encoder {
    pub fn new() -> Option<Self> {
        let mut encoder = OpusEncoder::new(
            SampleRate::Hz48000,
            Channels::Stereo,
            Application::RestrictedLowDelay,
        )
        .ok()?;
        encoder.set_bitrate(Bitrate::BitsPerSecond(NonZeroU32::new(96_000)?));
        encoder.set_complexity(5).ok()?;
        Some(Self(encoder))
    }

    pub fn encode(&mut self, stream: u32, number: u32, samples: &[f32; SAMPLES]) -> Option<Packet> {
        let mut data = [0; MAX_BYTES];
        let len = self.0.encode(samples, FRAMES, &mut data).ok()?;
        Some(Packet {
            stream,
            number,
            opus: Bytes::copy_from_slice(&data[..len]),
        })
    }
}

#[derive(Default)]
pub struct Playback {
    decoder: Option<Box<OpusDecoder>>,
    stream: Option<u32>,
    next: u32,
    pending: Option<Packet>,
}

impl Playback {
    pub fn push(&mut self, message: &Bytes, mut play: impl FnMut(u32, &[i16; SAMPLES])) {
        let Some(packet) = Packet::decode(message) else {
            return;
        };
        if packet.opus[0] & 0x9b != 0x90 {
            return;
        }
        if self.stream != Some(packet.stream) {
            if self
                .stream
                .is_some_and(|old| packet.stream.wrapping_sub(old) > i32::MAX as u32)
            {
                return;
            }
            self.stream = Some(packet.stream);
            self.reset(packet.number);
        }
        let gap = packet.number.wrapping_sub(self.next);
        if gap > i32::MAX as u32 {
            return;
        }
        match gap {
            0 => {
                self.write(packet.stream, &packet.opus, &mut play);
                if let Some(early) = self.pending.take() {
                    self.write(early.stream, &early.opus, &mut play);
                }
            }
            1 => self.pending = Some(packet),
            2 => {
                self.write(packet.stream, &[], &mut play);
                let pending = self.pending.take();
                let second = pending.as_ref().map_or(&[][..], |p| p.opus.as_ref());
                self.write(packet.stream, second, &mut play);
                self.write(packet.stream, &packet.opus, &mut play);
            }
            _ => {
                self.reset(packet.number);
                self.write(packet.stream, &packet.opus, &mut play);
            }
        }
    }

    fn reset(&mut self, number: u32) {
        self.next = number;
        self.pending = None;
        if let Some(decoder) = &mut self.decoder {
            decoder.reset_state();
        }
    }

    fn write(&mut self, stream: u32, opus: &[u8], play: &mut impl FnMut(u32, &[i16; SAMPLES])) {
        self.next = self.next.wrapping_add(1);
        if self.decoder.is_none() {
            self.decoder = OpusDecoder::new(SampleRate::Hz48000, Channels::Stereo)
                .ok()
                .map(Box::new);
        }
        let Some(decoder) = self.decoder.as_mut() else {
            return;
        };
        let mut pcm = [0; SAMPLES];
        if matches!(decoder.decode_i16(opus, FRAMES, &mut pcm), Ok(FRAMES)) {
            play(stream, &pcm);
        } else {
            decoder.reset_state();
        }
    }
}
