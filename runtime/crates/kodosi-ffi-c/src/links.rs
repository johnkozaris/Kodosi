use crate::KODOSI_FFI_DESER_FAILED;
use crate::instance::{answered, caught, payload};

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

/// Whether a text, as a camera reads it or a link carries it, is the invite of a friend.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_is_invite(text: *const u8, length: usize) -> bool {
    caught(false, || {
        unsafe { words(text, length) }.is_ok_and(kodosi_runtime::links::is_invite)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_is_device_link(
    text: *const u8,
    length: usize,
    approve: bool,
) -> bool {
    caught(false, || {
        unsafe { words(text, length) }
            .is_ok_and(|text| kodosi_runtime::links::is_device_link(text, approve))
    })
}

pub(crate) unsafe fn words<'a>(bytes: *const u8, length: usize) -> Result<&'a str, i32> {
    std::str::from_utf8(unsafe { payload(bytes, length) }?).map_err(|_| KODOSI_FFI_DESER_FAILED)
}
