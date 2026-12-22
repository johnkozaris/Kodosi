use super::{
    Arc, CString, Gate, KODOSI_FFI_BUSY, KODOSI_FFI_DESER_FAILED, KODOSI_FFI_OK,
    KODOSI_FFI_RUNTIME_STOPPED, KODOSI_FFI_SESSION_NOT_FOUND, KODOSI_FFI_STALE_SUBSCRIPTION,
    MAX_SUBSCRIPTIONS, Mutex, SubscriptionState, Uuid, c_char, c_void, lock, named_id, payload,
    text, with_instance,
};

struct Address<'a> {
    session: Uuid,
    name: &'a str,
    id: &'a str,
}

unsafe fn address<'a>(session: *const c_char, subscription: *const c_char) -> Option<Address<'a>> {
    let (session, name) = unsafe { named_id(session) }?;
    let id = unsafe { text(subscription) }?;
    Some(Address { session, name, id })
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
    with_instance(handle, |instance| {
        let Some(Address { session, id, .. }) = (unsafe { address(session_id, subscription_id) })
        else {
            return KODOSI_FFI_DESER_FAILED;
        };
        let Some((incarnation, _)) = (unsafe { named_id(expected_runtime_incarnation_id) }) else {
            return KODOSI_FFI_DESER_FAILED;
        };
        let bytes = match unsafe { payload(bytes, len) } {
            Ok(value) => value,
            Err(error) => return error,
        };
        let Some(subscription) = instance
            .state
            .subscription(session, id, subscription_generation)
        else {
            return KODOSI_FFI_STALE_SUBSCRIPTION;
        };
        let guard = lock(&subscription.connected);
        let Some(connected) = guard.as_ref() else {
            return KODOSI_FFI_SESSION_NOT_FOUND;
        };
        if incarnation != connected.incarnation {
            return KODOSI_FFI_STALE_SUBSCRIPTION;
        }
        let result = connected.input(&instance, session, bytes);
        drop(guard);
        result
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
        let Some(Address { session, id, name }) = (unsafe { address(session_id, subscription_id) })
        else {
            return KODOSI_FFI_DESER_FAILED;
        };
        if id.is_empty() {
            return KODOSI_FFI_DESER_FAILED;
        }
        if generation == 0 {
            return KODOSI_FFI_STALE_SUBSCRIPTION;
        }
        let (Ok(session_string), Ok(id)) = (CString::new(name), CString::new(id)) else {
            return KODOSI_FFI_DESER_FAILED;
        };
        let subscription = Arc::new(SubscriptionState {
            session: session_string,
            id,
            generation,
            cancel: instance.state.cancel.child_token(),
            refresh: tokio::sync::Notify::new(),
            gate: Gate::default(),
            serial: Mutex::new(()),
            connected: Mutex::new(None),
        });
        let prior = {
            let mut registry = lock(&instance.state.subscriptions);
            if instance.state.cancel.is_cancelled() {
                return KODOSI_FFI_RUNTIME_STOPPED;
            }
            if !registry.sessions.contains(&session) {
                return KODOSI_FFI_SESSION_NOT_FOUND;
            }
            if registry
                .generations
                .get(&session)
                .is_some_and(|last| generation <= *last)
            {
                return KODOSI_FFI_STALE_SUBSCRIPTION;
            }
            if !registry.generations.contains_key(&session)
                && registry.generations.len() >= MAX_SUBSCRIPTIONS
            {
                return KODOSI_FFI_BUSY;
            }
            registry.generations.insert(session, generation);
            registry.entries.insert(session, Arc::clone(&subscription))
        };
        if let Some(prior) = prior {
            prior.retire();
        }
        if !instance
            .link
            .connect_terminal(&instance, session, Arc::clone(&subscription))
        {
            subscription.retire();
            instance.state.remove(session, &subscription);
            return KODOSI_FFI_RUNTIME_STOPPED;
        }
        KODOSI_FFI_OK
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
        let Some(Address { session, id, .. }) = (unsafe { address(session_id, subscription_id) })
        else {
            return KODOSI_FFI_DESER_FAILED;
        };
        let Some(entry) = instance.state.subscription(session, id, generation) else {
            return KODOSI_FFI_STALE_SUBSCRIPTION;
        };
        entry.refresh.notify_one();
        KODOSI_FFI_OK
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
        let Some(Address { session, id, .. }) = (unsafe { address(session_id, subscription_id) })
        else {
            return KODOSI_FFI_DESER_FAILED;
        };
        let entry = lock(&instance.state.subscriptions)
            .remove_if(session, |entry| entry.matches(id, generation));
        let Some(entry) = entry else {
            return KODOSI_FFI_STALE_SUBSCRIPTION;
        };
        entry.retire();
        KODOSI_FFI_OK
    })
}
