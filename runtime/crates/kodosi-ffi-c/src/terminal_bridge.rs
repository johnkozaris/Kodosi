//! The calls with which the app opens a view of a terminal, types into it and closes it.

use std::{
    ffi::{c_char, c_void},
    sync::Arc,
};

use super::{
    KODOSI_FFI_DESER_FAILED, KODOSI_FFI_RUNTIME_STOPPED, KODOSI_FFI_STALE,
    callbacks::lock,
    instance::{id, payload, with_instance},
    views::View,
};

/// Opens a view of a session's terminal under a number that the app gives to no other view.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_terminal_connect(
    handle: *mut c_void,
    session_id: *const c_char,
    view: u64,
) -> i32 {
    with_instance(handle, |instance| {
        let session = unsafe { id(session_id) }?;
        let state = &instance.state;
        let view = Arc::new(View::new(view, state.cancel.child_token()));
        {
            let mut views = lock(&state.views);
            if state.cancel.is_cancelled() {
                return Err(KODOSI_FFI_RUNTIME_STOPPED);
            }
            if views.contains_key(&view.number) {
                return Err(KODOSI_FFI_DESER_FAILED);
            }
            views.insert(view.number, Arc::clone(&view));
        }
        let connecting = instance
            .link
            .connect_terminal(instance, session, Arc::clone(&view));
        if connecting.is_err() {
            state.ended(&view);
        }
        connecting
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_terminal_input(
    handle: *mut c_void,
    view: u64,
    bytes: *const u8,
    len: usize,
) -> i32 {
    with_instance(handle, |instance| {
        let bytes = unsafe { payload(bytes, len) }?;
        let view = instance.state.view(view)?;
        view.showing(|connected| connected.input(instance, bytes))
    })
}

/// Something new shows the view in the app, so it needs the whole screen once more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_terminal_refresh(handle: *mut c_void, view: u64) -> i32 {
    with_instance(handle, |instance| {
        instance.state.view(view)?.refresh.notify_one();
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_terminal_disconnect(handle: *mut c_void, view: u64) -> i32 {
    with_instance(handle, |instance| {
        let closed = lock(&instance.state.views).remove(&view);
        closed.ok_or(KODOSI_FFI_STALE)?.retire();
        Ok(())
    })
}
