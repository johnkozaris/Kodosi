use crate::KODOSI_FFI_DESER_FAILED;
use crate::instance::{answered, payload};
use crate::links::words as said;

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
    let words = Words {
        text,
        text_length,
        folder,
        folder_length,
        shown,
        shown_length,
    };
    unsafe {
        read(&words, out, capacity, |text, folder, shown| {
            serde_json::to_vec(&kodosi_runtime::prose::blocks(text, folder, shown))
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
    let words = Words {
        text,
        text_length,
        folder,
        folder_length,
        shown,
        shown_length,
    };
    unsafe {
        read(&words, out, capacity, |text, folder, shown| {
            serde_json::to_vec(&kodosi_runtime::prose::written(text, folder, shown, drawn))
        })
    }
}

struct Words {
    text: *const u8,
    text_length: usize,
    folder: *const u8,
    folder_length: usize,
    shown: *const u8,
    shown_length: usize,
}

unsafe fn read(
    words: &Words,
    out: *mut u8,
    capacity: usize,
    read: impl FnOnce(&str, Option<&str>, &[&str]) -> serde_json::Result<Vec<u8>>,
) -> i64 {
    unsafe {
        answered(out, capacity, || {
            let text = said(words.text, words.text_length)?;
            let folder = said(words.folder, words.folder_length)?;
            let shown = said(words.shown, words.shown_length)?;
            let folder = (!folder.is_empty()).then_some(folder);
            let shown: Vec<&str> = shown.lines().filter(|path| !path.is_empty()).collect();
            read(text, folder, &shown).map_err(|_| KODOSI_FFI_DESER_FAILED)
        })
    }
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
            let text = said(text, text_length)?;
            let names = payload(names, names_length)?;
            let names = if names.is_empty() {
                Ok(Vec::new())
            } else {
                serde_json::from_slice::<Vec<Vec<String>>>(names)
            };
            let runs = names
                .and_then(|names| serde_json::to_vec(&kodosi_runtime::prose::inline(text, &names)));
            runs.map_err(|_| KODOSI_FFI_DESER_FAILED)
        })
    }
}
