//! What only a computer has: one app that owns the window and takes what other starts hand over, a host to
//! stop, a command line and the stage of its sessions.

use std::{
    ffi::{CString, OsString, c_char, c_void},
    ptr,
    sync::{Arc, Mutex},
    time::Duration,
};

use kodosi_runtime::{
    Config, Error, diagnostics,
    local_host::{self, AppClaim, Forwarded},
    stage::{Stage, step},
};
use serde_json::Value;
use tokio::runtime::Runtime as Executor;
use tokio_util::sync::CancellationToken;

use super::{
    ActivationCb, KODOSI_ACTIVATION_MAX_BYTES, KODOSI_APP_FORWARDED, KODOSI_APP_OWNER,
    KODOSI_APP_SECONDARY, KODOSI_CLI_FAILED, KODOSI_CLI_NOT_INVOKED, KODOSI_FFI_DESER_FAILED,
    KODOSI_HOST_STOP_ACCEPTED, KODOSI_HOST_STOP_FAILED, KODOSI_HOST_STOP_REFUSED,
    KODOSI_HOST_STOP_UNREACHABLE, KODOSI_START_ALREADY_ACTIVE, KODOSI_START_FAILED,
    KODOSI_START_INVALID_CALLBACKS, KODOSI_START_REJECTED, Started,
    callbacks::{CallbackScope, Gate, UserData, lock},
    instance::{self, caught, payload},
    start_error, start_failure,
};

const FORWARD_WAIT: Duration = Duration::from_secs(10);

static APP: Mutex<Option<App>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct Activation {
    callback: unsafe extern "C" fn(*const u8, usize, *mut c_void),
    userdata: UserData,
}

struct App {
    config: Config,
    /// The app reads this path as long as it runs.
    preferences: Option<CString>,
    activation: Activation,
    owner: Option<Owner>,
}

struct Owner {
    gate: Arc<Gate>,
    stop: CancellationToken,
    thread: std::thread::JoinHandle<()>,
}

pub(super) unsafe fn claim_app(
    on_activation: ActivationCb,
    userdata: *mut c_void,
    preferences: *mut *const c_char,
) -> Started<i32> {
    let (Some(callback), false) = (on_activation, preferences.is_null()) else {
        return Err(start_failure(
            KODOSI_START_INVALID_CALLBACKS,
            "The activation callback or the preferences output is missing.",
        ));
    };
    let activation = Activation {
        callback,
        userdata: UserData(userdata),
    };
    let config = Config::load().map_err(start_error)?;
    unsafe { prepare(config, activation, preferences) }
}

unsafe fn prepare(
    config: Config,
    activation: Activation,
    preferences: *mut *const c_char,
) -> Started<i32> {
    let mut app = lock(&APP);
    if app.is_some() {
        return Err(start_failure(
            KODOSI_START_ALREADY_ACTIVE,
            "This process already prepared the Kodosi app.",
        ));
    }
    let path = config.preferences.as_deref().map(|path| {
        let path = path.to_str().and_then(|path| CString::new(path).ok());
        path.ok_or_else(|| {
            start_failure(
                KODOSI_START_REJECTED,
                "The isolated preferences path must be UTF-8.",
            )
        })
    });
    let path = path.transpose()?;
    let claim = local_host::claim_app(&config.data_root).map_err(start_error)?;
    let owner = claim.map(|claim| own(&config, claim, activation));
    let prepared = app.insert(App {
        preferences: path,
        activation,
        owner: owner.transpose()?,
        config,
    });
    let path = prepared.preferences.as_ref();
    unsafe { preferences.write(path.map_or(ptr::null(), |path| path.as_ptr())) };
    Ok(match prepared.owner {
        Some(_) => KODOSI_APP_OWNER,
        None => KODOSI_APP_SECONDARY,
    })
}

pub(super) unsafe fn forward_activation(json: *const u8, length: usize) -> Started<i32> {
    let activation = (length <= KODOSI_ACTIVATION_MAX_BYTES)
        .then(|| unsafe { payload(json, length) }.ok())
        .flatten()
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
        .filter(Value::is_object)
        .ok_or_else(|| {
            start_failure(
                KODOSI_START_REJECTED,
                "An activation must be a JSON object within its bound.",
            )
        })?;
    let root = match lock(&APP).as_ref() {
        None => {
            return Err(start_failure(
                KODOSI_START_FAILED,
                "Prepare the Kodosi app before forwarding an activation.",
            ));
        }
        Some(app) if app.owner.is_some() => return Ok(KODOSI_APP_OWNER),
        Some(app) => app.config.data_root.clone(),
    };
    let forwarded = small_executor()
        .map_err(start_error)?
        .block_on(local_host::forward_activation(
            &root,
            &activation,
            FORWARD_WAIT,
        ))
        .map_err(start_error)?;
    let claim = match forwarded {
        Forwarded::Delivered => return Ok(KODOSI_APP_FORWARDED),
        Forwarded::Claimed(claim) => claim,
    };
    let mut prepared = lock(&APP);
    let app = prepared.as_mut().ok_or_else(|| {
        start_failure(
            KODOSI_START_FAILED,
            "The Kodosi app closed while it forwarded an activation.",
        )
    })?;
    app.owner = Some(own(&app.config, claim, app.activation)?);
    Ok(KODOSI_APP_OWNER)
}

fn small_executor() -> std::io::Result<Executor> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

fn own(config: &Config, claim: AppClaim, activation: Activation) -> Started<Owner> {
    let gate = Arc::new(Gate::default());
    let stop = CancellationToken::new();
    let (ready, started) = std::sync::mpsc::sync_channel(1);
    let serving = {
        let (gate, stop) = (Arc::clone(&gate), stop.clone());
        move || {
            if let Err(error) = serve(claim, activation, gate, &stop, &ready) {
                let _ = ready.send(Err(error));
            }
        }
    };
    let thread = std::thread::Builder::new()
        .name("kodosi-app".into())
        .spawn(serving)
        .map_err(start_error)?;
    match started.recv() {
        Ok(Ok(())) => {
            diagnostics::install(&config.data_root, diagnostics::Role::App);
            Ok(Owner { gate, stop, thread })
        }
        Ok(Err(error)) => Err(start_error(error)),
        Err(_) => Err(start_failure(
            KODOSI_START_FAILED,
            "The app endpoint stopped before it was ready.",
        )),
    }
}

fn serve(
    claim: AppClaim,
    activation: Activation,
    gate: Arc<Gate>,
    stop: &CancellationToken,
    ready: &std::sync::mpsc::SyncSender<Result<(), Error>>,
) -> Result<(), Error> {
    let deliver = move |bytes: Vec<u8>| {
        let Some(_permit) = gate.enter() else {
            return false;
        };
        let _scope = CallbackScope::enter(&gate);
        unsafe {
            (activation.callback)(bytes.as_ptr(), bytes.len(), activation.userdata.get());
        }
        true
    };
    small_executor()?.block_on(async {
        let server = local_host::serve_activations(claim, deliver).await?;
        let _ = ready.send(Ok(()));
        stop.cancelled().await;
        server.shutdown().await;
        Ok(())
    })
}

pub(super) fn close_app() {
    let app = lock(&APP).take();
    let Some(owner) = app.and_then(|app| app.owner) else {
        return;
    };
    owner.gate.close();
    owner.stop.cancel();
    if !CallbackScope::within(&owner.gate) {
        owner.gate.wait();
        drop(owner.thread.join());
    }
}

pub(super) fn executor() -> std::io::Result<Executor> {
    Executor::new()
}

pub(super) fn start_config() -> Started<Config> {
    match lock(&APP).as_ref() {
        None => Config::load().map_err(start_error),
        Some(app) if app.owner.is_some() => Ok(app.config.clone()),
        Some(_) => Err(start_failure(
            KODOSI_START_REJECTED,
            "Another Kodosi app owns this data folder.",
        )),
    }
}

pub(super) fn stop_host(force: bool, update: bool) -> i32 {
    if update && !force {
        let quiet =
            instance::running().is_some_and(|app| app.executor.block_on(app.link.stop_if_quiet()));
        return if quiet {
            KODOSI_HOST_STOP_ACCEPTED
        } else {
            KODOSI_HOST_STOP_REFUSED
        };
    }
    let stop = || {
        let prepared = lock(&APP).as_ref().map(|app| app.config.clone());
        let config = prepared.map_or_else(Config::load, Ok)?;
        let stopping = local_host::stop_other_host(&config.data_root, force, update);
        Executor::new()?.block_on(stopping)
    };
    match stop() {
        Ok(()) => KODOSI_HOST_STOP_ACCEPTED,
        Err(Error::HostBusy(_)) => KODOSI_HOST_STOP_REFUSED,
        Err(Error::Io(error))
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            KODOSI_HOST_STOP_UNREACHABLE
        }
        Err(_) => KODOSI_HOST_STOP_FAILED,
    }
}

pub(super) fn run_cli(invocation: Vec<OsString>) -> i32 {
    if !kodosi_runtime::cli::is_invocation(&invocation) {
        return KODOSI_CLI_NOT_INVOKED;
    }
    kodosi_os::process::reset_signals();
    caught(KODOSI_CLI_FAILED, || {
        Executor::new().map_or(KODOSI_CLI_FAILED, |executor| {
            i32::from(executor.block_on(kodosi_runtime::cli::run_with(invocation)))
        })
    })
}

pub(super) fn step_stage(stage: &[u8], action: &[u8]) -> Result<Vec<u8>, i32> {
    let stage = if stage.is_empty() {
        Ok(Stage::default())
    } else {
        serde_json::from_slice(stage)
    };
    let (Ok(stage), Ok(action)) = (stage, serde_json::from_slice(action)) else {
        return Err(KODOSI_FFI_DESER_FAILED);
    };
    serde_json::to_vec(&step(stage, action)).map_err(|_| KODOSI_FFI_DESER_FAILED)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    use crate::app::kodosi_close_app;

    struct Probe {
        delivered: std::sync::mpsc::SyncSender<Vec<u8>>,
        release: Mutex<std::sync::mpsc::Receiver<()>>,
    }

    unsafe extern "C" fn record(json: *const u8, length: usize, userdata: *mut c_void) {
        let probe = unsafe { &*userdata.cast::<Probe>() };
        let json = unsafe { std::slice::from_raw_parts(json, length) }.to_vec();
        probe.delivered.send(json).unwrap();
        lock(&probe.release).recv().unwrap();
    }

    fn launch(root: &std::path::Path, route: &str) -> std::thread::JoinHandle<bool> {
        let root = root.to_owned();
        let activation = serde_json::json!({ "route": route });
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(local_host::forward_activation(
                    &root,
                    &activation,
                    Duration::from_secs(5),
                ))
                .is_ok()
        })
    }

    #[test]
    fn a_prepared_app_serves_activations_and_closes_after_its_callback() {
        let directory = tempfile::tempdir().unwrap();
        let isolated = kodosi_os::fs::canonicalize(directory.path()).unwrap();
        let config = Config {
            data_root: isolated.join("core"),
            preferences: Some(isolated.join("preferences.ini")),
            home: isolated.clone(),
            initial_shell: None,
            backend_url: "http://127.0.0.1:1".parse().unwrap(),
            oidc_issuer: "http://127.0.0.1:1".to_owned(),
            oidc_client_id: "kodosi-test".to_owned(),
            oidc_scopes: vec!["openid".to_owned()],
            secret_service: "kodosi.isolated".to_owned(),
            isolated: true,
            host: kodosi_runtime::HostKind::Background,
        };
        kodosi_os::fs::create_private_dir(&config.data_root).unwrap();
        let root = config.data_root.clone();
        let (delivered, received) = std::sync::mpsc::sync_channel(4);
        let (release, released) = std::sync::mpsc::channel();
        let probe = Probe {
            delivered,
            release: Mutex::new(released),
        };
        let activation = Activation {
            callback: record,
            userdata: UserData((&raw const probe).cast_mut().cast()),
        };
        let mut preferences = std::ptr::null();
        assert!(matches!(
            unsafe { prepare(config.clone(), activation, &raw mut preferences) },
            Ok(KODOSI_APP_OWNER)
        ));
        assert_eq!(
            unsafe { std::ffi::CStr::from_ptr(preferences) }
                .to_str()
                .unwrap(),
            isolated.join("preferences.ini").to_str().unwrap()
        );
        assert!(unsafe { prepare(config, activation, &raw mut preferences) }.is_err());
        assert!(start_config().is_ok_and(|config| config.data_root == root));

        release.send(()).unwrap();
        assert!(launch(&root, "kodosi://first").join().unwrap());
        assert_eq!(
            received.recv().unwrap(),
            format!(
                r#"{{"appVersion":"{}","route":"kodosi://first"}}"#,
                kodosi_runtime::PRODUCT_VERSION
            )
            .as_bytes()
        );

        let second = launch(&root, "kodosi://second");
        assert_eq!(
            received.recv().unwrap(),
            format!(
                r#"{{"appVersion":"{}","route":"kodosi://second"}}"#,
                kodosi_runtime::PRODUCT_VERSION
            )
            .as_bytes()
        );
        let (signal, finished) = std::sync::mpsc::channel();
        let closing = std::thread::spawn(move || {
            let runtime = Gate::default();
            let _permit = runtime.enter();
            let _callback = CallbackScope::enter(&runtime);
            kodosi_close_app();
            signal.send(()).unwrap();
        });
        assert!(finished.recv_timeout(Duration::from_millis(200)).is_err());
        release.send(()).unwrap();
        finished.recv_timeout(Duration::from_secs(5)).unwrap();
        closing.join().unwrap();
        assert!(second.join().unwrap());

        assert!(start_config().is_ok_and(|config| config.data_root != root));
        assert!((0..100).any(|_| {
            let claimed = local_host::claim_app(&root).unwrap().is_some();
            if !claimed {
                std::thread::sleep(Duration::from_millis(10));
            }
            claimed
        }));
        kodosi_close_app();
    }
}
