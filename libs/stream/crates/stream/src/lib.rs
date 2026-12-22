#![forbid(unsafe_code)]

mod codec;
pub mod detail;
#[cfg(feature = "host")]
mod flow;
mod frame;
pub mod media;
mod pace;
#[cfg(feature = "host")]
mod pictures;
#[cfg(feature = "host")]
pub mod pipe;
pub mod sound;
pub mod viewer;

pub use codec::{Codec, Decoder, EncoderCommand, Format, Settings, Viewing};
#[cfg(feature = "host")]
pub use flow::{Flow, HOPELESS};
pub use frame::{Encoded, FrameKind, Region, precedes};
pub use pace::Pace;
#[cfg(feature = "host")]
pub use pictures::Pictures;
pub use viewer::Size;
