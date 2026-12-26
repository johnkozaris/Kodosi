use kodosi_runtime::links::{Scanned, scanned};

use crate::instance::{answered, caught, payload};
use crate::{
    KODOSI_FFI_DESER_FAILED, KODOSI_SCANNED_APPROVE, KODOSI_SCANNED_INVITE, KODOSI_SCANNED_JOIN,
    KODOSI_SCANNED_NOTHING,
};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_link_decision(
    link: *const u8,
    link_length: usize,
    computer: *const u8,
    computer_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    unsafe {
        answered(out, capacity, || {
            let link = words(link, link_length)?;
            let computer = words(computer, computer_length)?;
            serde_json::to_vec(&kodosi_runtime::links::decide(link, Some(computer)))
                .map_err(|_| KODOSI_FFI_DESER_FAILED)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_canvas_link(
    link: *const u8,
    link_length: usize,
    home: *const u8,
    home_length: usize,
    files: *const u8,
    files_length: usize,
    tabs: *const u8,
    tabs_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    unsafe {
        answered(out, capacity, || {
            let files = words(files, files_length)?.lines().collect::<Vec<_>>();
            let tabs = words(tabs, tabs_length)?.lines().collect::<Vec<_>>();
            let key = kodosi_runtime::links::on_canvas(
                words(link, link_length)?,
                words(home, home_length)?,
                &files,
                &tabs,
            );
            Ok(key.unwrap_or_default().into_bytes())
        })
    }
}

/// What a text is for that a camera read or a link carried: one of `KODOSI_SCANNED_...`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_scanned(text: *const u8, length: usize) -> i32 {
    caught(KODOSI_SCANNED_NOTHING, || {
        let text = unsafe { words(text, length) };
        match text.ok().and_then(scanned) {
            None => KODOSI_SCANNED_NOTHING,
            Some(Scanned::Invite) => KODOSI_SCANNED_INVITE,
            Some(Scanned::Join) => KODOSI_SCANNED_JOIN,
            Some(Scanned::Approve) => KODOSI_SCANNED_APPROVE,
        }
    })
}

pub(crate) unsafe fn words<'a>(bytes: *const u8, length: usize) -> Result<&'a str, i32> {
    std::str::from_utf8(unsafe { payload(bytes, length) }?).map_err(|_| KODOSI_FFI_DESER_FAILED)
}
