use kodosi_runtime::{
    chat::{DraftAction, joined},
    protocol::ChatDraft,
};

use crate::KODOSI_FFI_DESER_FAILED;
use crate::instance::{answered, payload};
use crate::links::words;

/// What a person has not sent yet, after one action on it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_draft_step(
    draft: *const u8,
    draft_length: usize,
    action: *const u8,
    action_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    unsafe {
        answered(out, capacity, || {
            let (draft, action) = (
                payload(draft, draft_length)?,
                payload(action, action_length)?,
            );
            let draft = serde_json::from_slice::<ChatDraft>(draft);
            let action = serde_json::from_slice::<DraftAction>(action);
            let (Ok(draft), Ok(action)) = (draft, action) else {
                return Err(KODOSI_FFI_DESER_FAILED);
            };
            serde_json::to_vec(&draft.step(action)).map_err(|_| KODOSI_FFI_DESER_FAILED)
        })
    }
}

/// Two pieces of text as one, with a space between them where their writing has one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_joined_words(
    before: *const u8,
    before_length: usize,
    after: *const u8,
    after_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    unsafe {
        answered(out, capacity, || {
            let both = joined(words(before, before_length)?, words(after, after_length)?);
            Ok(both.into_bytes())
        })
    }
}
