use kodosi_runtime::canvas::view::{View, step};

use crate::KODOSI_FFI_DESER_FAILED;
use crate::instance::{answered, payload};

/// Takes one action on a device's view of a canvas. An empty `view` is a session seen for
/// the first time.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_canvas_step(
    view: *const u8,
    view_length: usize,
    action: *const u8,
    action_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    unsafe {
        answered(out, capacity, || {
            let (view, action) = (payload(view, view_length)?, payload(action, action_length)?);
            let view = if view.is_empty() {
                Ok(View::default())
            } else {
                serde_json::from_slice(view)
            };
            let (Ok(view), Ok(action)) = (view, serde_json::from_slice(action)) else {
                return Err(KODOSI_FFI_DESER_FAILED);
            };
            serde_json::to_vec(&step(view, action)).map_err(|_| KODOSI_FFI_DESER_FAILED)
        })
    }
}
