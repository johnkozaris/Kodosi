pub mod diff;
mod find;
mod fragment;
mod look;
mod map;
pub mod merge;
mod node;
mod replace;
mod resolved;
mod schema;
mod selection;
mod step;

pub use find::places_of;
pub use fragment::{Fragment, Slice};
pub use look::RunLook;
pub use map::StepMap;
pub use node::{Attrs, Mark, Node};
pub use resolved::ResolvedPos;
pub use schema::{MarkId, NodeId, Schema};
pub use selection::Selection;
pub use step::Step;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Failed(pub String);

pub(crate) fn failed<T>(message: impl Into<String>) -> Result<T, Failed> {
    Err(Failed(message.into()))
}
