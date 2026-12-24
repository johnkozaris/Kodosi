use kodosi_runtime::terminal;

use super::instance::{caught, payload};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_picture_side(
    head: *const u8,
    head_length: usize,
    width: u32,
    height: u32,
    length: u64,
) -> u32 {
    caught(terminal::MOST_PICTURE_SIDE, || {
        let head = unsafe { payload(head, head_length) }.unwrap_or_default();
        terminal::picture_side(head, width, height, length).unwrap_or(0)
    })
}
