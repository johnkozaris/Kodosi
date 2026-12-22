use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    Hevc,
}

impl Codec {
    #[cfg(feature = "host")]
    pub(crate) fn can_deliver(self, decoders: &[Decoder], message: &[u8]) -> bool {
        (self == Self::H264 || decoders.iter().any(|decoder| decoder.codec == self))
            && (message.first() != Some(&crate::detail::MESSAGE)
                || decoders.iter().any(|decoder| decoder.detail))
    }

    pub const fn wire(self) -> u8 {
        match self {
            Self::H264 => 0,
            Self::Hevc => 1,
        }
    }

    pub const fn from_wire(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::H264),
            1 => Some(Self::Hevc),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decoder {
    pub codec: Codec,
    #[serde(default)]
    pub hardware: bool,
    #[serde(default)]
    pub detail: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Format {
    pub codec: Codec,
    pub anchors: bool,
    pub detail: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub format: Format,
    pub bitrate: u32,
    pub pace: crate::Pace,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EncoderCommand {
    Keyframe,
    /// The next picture builds only on one that every viewer has.
    Recover,
    /// Every viewer has the pictures with these marks.
    Held(Vec<u64>),
    Bitrate(u32),
    Pace(crate::Pace),
    Format(Format),
}

impl Default for Format {
    fn default() -> Self {
        Self {
            codec: Codec::H264,
            anchors: false,
            detail: false,
        }
    }
}

/// What a viewer can show.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Viewing {
    pub decoders: Vec<Decoder>,
    /// It goes on after a gap at a picture that builds on one it has.
    #[serde(default)]
    pub anchors: bool,
}

#[cfg(feature = "host")]
pub(crate) fn choose<'a>(
    encodable: &[Codec],
    viewers: impl IntoIterator<Item = &'a Viewing>,
) -> Format {
    let mut hevc = encodable.contains(&Codec::Hevc);
    let mut anchors = true;
    let mut detail = false;
    for viewing in viewers {
        detail |= viewing.decoders.iter().any(|decoder| decoder.detail);
        hevc &= viewing
            .decoders
            .iter()
            .any(|decoder| decoder.codec == Codec::Hevc && decoder.hardware);
        anchors &= viewing.anchors;
    }
    Format {
        codec: if hevc { Codec::Hevc } else { Codec::H264 },
        anchors: hevc && anchors,
        detail,
    }
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;

    #[test]
    fn everyone_can_show_what_is_chosen() {
        let viewing = |codec, hardware, anchors| Viewing {
            decoders: vec![Decoder {
                codec,
                hardware,
                detail: false,
            }],
            anchors,
        };
        let good = viewing(Codec::Hevc, true, true);
        let chosen = |encodable: &[Codec], other: Viewing| {
            let format = choose(encodable, [&good, &other]);
            (format.codec, format.anchors)
        };
        let both = [Codec::H264, Codec::Hevc];
        for (encodable, other, expected) in [
            (&both[..], good.clone(), (Codec::Hevc, true)),
            (
                &both,
                viewing(Codec::Hevc, true, false),
                (Codec::Hevc, false),
            ),
            (
                &both,
                viewing(Codec::Hevc, false, true),
                (Codec::H264, false),
            ),
            (
                &both,
                viewing(Codec::H264, true, true),
                (Codec::H264, false),
            ),
            (&both[..1], good.clone(), (Codec::H264, false)),
        ] {
            assert_eq!(chosen(encodable, other), expected);
        }
    }
}
