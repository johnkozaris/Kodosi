//! Writes the contract file between the engine and the apps from the types of the engine.

use std::{
    fs,
    path::{Path, PathBuf},
};

use kodosi_runtime::{Result, chat, pipe, protocol};
use serde_json::{Map, Value, json};

mod brief;
mod shapes;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;

use brief::{fields_of, shown, write};
use shapes::{Direction, Names, schema};

/// The fields that every message of a kind has around its own.
fn envelope(around: &Value, body: &Value, names: &Names) -> Value {
    let (mut around, body) = (around["oneOf"][0].clone(), &body["oneOf"][0]);
    if let Some(fields) = around["properties"].as_object_mut() {
        fields.retain(|name, _| body["properties"].get(name).is_none());
    }
    fields_of(&around, None, names)
}

fn rendered() -> Result<String> {
    let names = Names::default();
    let part = |shape: Result<Value>| {
        shape.inspect(|shape| drop(names.borrow_mut().remove(&shape.to_string())))
    };
    let event = part(schema::<protocol::Event>(Direction::Output, &names))?;
    let events = part(schema::<protocol::EventBody>(Direction::Output, &names))?;
    let frames = part(schema::<chat::ChatFrame>(Direction::Output, &names))?;
    let command = part(schema::<protocol::CommandEnvelope>(
        Direction::Input,
        &names,
    ))?;
    let commands = part(schema::<protocol::Command>(Direction::Input, &names))?;
    let requests = part(schema::<chat::ChatRequest>(Direction::Input, &names))?;
    let named = names.borrow().values().cloned().collect::<Vec<_>>();
    let mut types = named
        .iter()
        .filter_map(|(name, shape)| Some((name.clone()?, shown(shape, &names))))
        .collect::<Map<_, _>>();
    // The parts of a flattened type stand where it is used, so nothing names it.
    types.remove("Reply");
    let value = json!({
        "protocolVersion":protocol::VERSION,
        "types":types,
        "everyCommand":envelope(&command, &commands, &names),
        "commands":shown(&commands, &names),
        "everyEvent":envelope(&event, &events, &names),
        "events":shown(&events, &names),
        "chat":{"pipe":pipe::CHAT_PIPE,"frames":shown(&frames, &names),"requests":shown(&requests, &names)},
        "video":video(),
    });
    let mut out = String::new();
    write(&value, 0, &mut out);
    Ok(out + "\n")
}

fn video() -> Value {
    json!({
        "detail":"on_video_detail receives a borrowed binary Selkies still update (8). A reset or clear applies to the immediately following video frame. A partially superseded tile has local kind 3: after the tile rectangle, a big-endian u16 count and that many tile-relative (x,y,width,height) u16 rectangles restrict the following PNG to unchanged pixels. The runtime returns tile receipts separately. The app acknowledges video only.",
        "calls":"after kodosi_video_watch the runtime calls on_video_message, on_video_detail, on_video_sound and on_video_frame of the pipe in pipe order, on a thread of that pipe and never two at once, and on_video_frame only with frames that the decoder can take; the app waits for a slow decoder up to about a second and returns failed only when the decoder cannot go on",
        "acknowledgements":"the runtime acknowledges each frame of the pipe in arrival order: a frame that the decoder cannot take when it arrives, a frame handed to the app when on_video_frame returns; it asks for a keyframe after failed and kodosi_video_restart, and once a second while it waits and frames keep coming",
        "stale":"on_video_stale says true when the picture is not the stream's newest any more, because a repair took longer than a moment or the stream went silent, so the app rests it; false when it is the newest again without a frame; the next on_video_frame ends a rest too",
        "connection":"a desktop app watches each pipe on its own local connection whose hello names the pipe: the host sends 0 and JSON, 1 and a frame, 3 and browser audio, 8 and an original-color tile, or 2 with the flag of on_video_stale (1 or 0); the app answers each video frame with 3 (taken) or 4 (failed) and sends 5 when its decoder starts over",
    })
}

fn contract_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../protocol/desktop-runtime.json")
}

fn main() -> Result<()> {
    fs::write(contract_file(), rendered()?)?;
    Ok(())
}
