use kodosi_runtime::prose;

use crate::KODOSI_FFI_DESER_FAILED;
use crate::instance::{answered, payload};
use crate::links::words;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_prose(
    text: *const u8,
    text_length: usize,
    folder: *const u8,
    folder_length: usize,
    shown: *const u8,
    shown_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    unsafe {
        answered(out, capacity, || {
            let text = words(text, text_length)?;
            let folder = named(words(folder, folder_length)?);
            let shown = paths(words(shown, shown_length)?);
            serde_json::to_vec(&prose::blocks(text, folder, &shown))
                .map_err(|_| KODOSI_FFI_DESER_FAILED)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_prose_written(
    text: *const u8,
    text_length: usize,
    folder: *const u8,
    folder_length: usize,
    shown: *const u8,
    shown_length: usize,
    drawn: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    unsafe {
        answered(out, capacity, || {
            let text = words(text, text_length)?;
            let folder = named(words(folder, folder_length)?);
            let shown = paths(words(shown, shown_length)?);
            serde_json::to_vec(&prose::written(text, folder, &shown, drawn))
                .map_err(|_| KODOSI_FFI_DESER_FAILED)
        })
    }
}

fn named(folder: &str) -> Option<&str> {
    Some(folder).filter(|folder| !folder.is_empty())
}

fn paths(shown: &str) -> Vec<&str> {
    shown.lines().filter(|path| !path.is_empty()).collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_prose_inline(
    text: *const u8,
    text_length: usize,
    names: *const u8,
    names_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    unsafe {
        answered(out, capacity, || {
            let text = words(text, text_length)?;
            let names = match payload(names, names_length)? {
                [] => Vec::new(),
                names => serde_json::from_slice::<Vec<Vec<String>>>(names)
                    .map_err(|_| KODOSI_FFI_DESER_FAILED)?,
            };
            serde_json::to_vec(&prose::inline(text, &names)).map_err(|_| KODOSI_FFI_DESER_FAILED)
        })
    }
}
