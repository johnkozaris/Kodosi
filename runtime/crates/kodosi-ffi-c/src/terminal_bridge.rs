//! The calls with which the app opens a view of a terminal, types into it and closes it.

use std::{
    ffi::{c_char, c_void},
    sync::Arc,
};

use uuid::Uuid;

use super::{
    KODOSI_FFI_DESER_FAILED, KODOSI_FFI_RUNTIME_STOPPED, KODOSI_FFI_STALE_SUBSCRIPTION,
    callbacks::lock,
    instance::{Instance, name, named_id, payload, with_instance},
    subscriptions::SubscriptionState,
};

/// The view that the app means, as long as it is open.
unsafe fn view(
    instance: &Instance,
    session: *const c_char,
    id: *const c_char,
    generation: u64,
) -> Result<(Uuid, Arc<SubscriptionState>), i32> {
    let ((session, _), id) = unsafe { (named_id(session)?, name(id)?) };
    let view = instance.state.subscription(session, id, generation)?;
    Ok((session, view))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_terminal_input(
    handle: *mut c_void,
    session_id: *const c_char,
    expected_runtime_incarnation_id: *const c_char,
    subscription_id: *const c_char,
    subscription_generation: u64,
    bytes: *const u8,
    len: usize,
) -> i32 {
    with_instance(handle, |instance| unsafe {
        let (session, view) = view(
            instance,
            session_id,
            subscription_id,
            subscription_generation,
        )?;
        let (incarnation, _) = named_id(expected_runtime_incarnation_id)?;
        let bytes = payload(bytes, len)?;
        view.showing(incarnation, |connected| {
            connected.input(instance, session, bytes)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_terminal_connect(
    handle: *mut c_void,
    session_id: *const c_char,
    subscription_id: *const c_char,
    generation: u64,
) -> i32 {
    with_instance(handle, |instance| {
        let ((session, name), id) = unsafe { (named_id(session_id)?, name(subscription_id)?) };
        if id.is_empty() {
            return Err(KODOSI_FFI_DESER_FAILED);
        }
        if generation == 0 {
            return Err(KODOSI_FFI_STALE_SUBSCRIPTION);
        }
        let state = &instance.state;
        let cancel = state.cancel.child_token();
        let view = Arc::new(SubscriptionState::new(name, id, generation, cancel)?);
        let prior = {
            let mut views = lock(&state.subscriptions);
            if state.cancel.is_cancelled() {
                return Err(KODOSI_FFI_RUNTIME_STOPPED);
            }
            views.open(session, &view)?
        };
        if let Some(prior) = prior {
            prior.retire();
        }
        let connecting = instance
            .link
            .connect_terminal(instance, session, Arc::clone(&view));
        if connecting.is_err() {
            state.ended(session, &view);
        }
        connecting
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_terminal_refresh(
    handle: *mut c_void,
    session_id: *const c_char,
    subscription_id: *const c_char,
    generation: u64,
) -> i32 {
    with_instance(handle, |instance| {
        let (_, view) = unsafe { view(instance, session_id, subscription_id, generation) }?;
        view.refresh.notify_one();
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_terminal_disconnect(
    handle: *mut c_void,
    session_id: *const c_char,
    subscription_id: *const c_char,
    generation: u64,
) -> i32 {
    with_instance(handle, |instance| {
        let ((session, _), id) = unsafe { (named_id(session_id)?, name(subscription_id)?) };
        let view = lock(&instance.state.subscriptions)
            .remove_if(session, |view| view.matches(id, generation))
            .ok_or(KODOSI_FFI_STALE_SUBSCRIPTION)?;
        view.retire();
        Ok(())
    })
}
