use std::ffi::{c_char, c_void};

use kodosi_runtime::diagnostics;

use super::{
    ActivationCb, KODOSI_APP_FAILED, KODOSI_FFI_DESER_FAILED, KODOSI_LOG_ERROR, KODOSI_LOG_INFO,
    KODOSI_LOG_WARNING, here,
    instance::{done, payload},
    starting,
};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_prepare(
    on_activation: ActivationCb,
    userdata: *mut c_void,
    preferences: *mut *const c_char,
) -> i32 {
    starting(KODOSI_APP_FAILED, || unsafe {
        here::claim_app(on_activation, userdata, preferences)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_forward_activation(json: *const u8, length: usize) -> i32 {
    starting(KODOSI_APP_FAILED, || unsafe {
        here::forward_activation(json, length)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_log(level: i32, utf8: *const u8, length: usize) -> i32 {
    done(|| {
        let level = match level {
            KODOSI_LOG_INFO => tracing::Level::INFO,
            KODOSI_LOG_WARNING => tracing::Level::WARN,
            KODOSI_LOG_ERROR => tracing::Level::ERROR,
            _ => return Err(KODOSI_FFI_DESER_FAILED),
        };
        diagnostics::client(level, unsafe { payload(utf8, length) }?);
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn kodosi_close_app() {
    here::close_app();
}
