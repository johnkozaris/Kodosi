//! A phone runs no sessions of its own, so it has no host, no command line and no other start of the app.

use std::ffi::{OsString, c_char, c_void};

use kodosi_runtime::Config;
use tokio::runtime::Runtime as Executor;

use super::{
    ActivationCb, KODOSI_CLI_NOT_INVOKED, KODOSI_FFI_PLATFORM_FAILED, KODOSI_HOST_STOP_UNREACHABLE,
    KODOSI_START_REJECTED, KodosiStartFailure, Started, start_error, start_failure,
};

pub(super) unsafe fn claim_app(
    _: ActivationCb,
    _: *mut c_void,
    _: *mut *const c_char,
) -> Started<i32> {
    Err(no_app_to_claim())
}

pub(super) unsafe fn forward_activation(_: *const u8, _: usize) -> Started<i32> {
    Err(no_app_to_claim())
}

fn no_app_to_claim() -> Box<KodosiStartFailure> {
    start_failure(
        KODOSI_START_REJECTED,
        "A viewer runtime has no app instance to claim.",
    )
}

pub(super) const fn close_app() {}

pub(super) fn executor() -> std::io::Result<Executor> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
}

pub(super) fn start_config() -> Started<Config> {
    Config::load().map_err(start_error)
}

pub(super) const fn stop_host(_: bool, _: bool) -> i32 {
    KODOSI_HOST_STOP_UNREACHABLE
}

pub(super) fn run_cli(_: Vec<OsString>) -> i32 {
    KODOSI_CLI_NOT_INVOKED
}

pub(super) const fn step_stage(_: &[u8], _: &[u8]) -> Result<Vec<u8>, i32> {
    Err(KODOSI_FFI_PLATFORM_FAILED)
}
