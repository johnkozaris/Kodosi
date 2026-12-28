use cua_driver_core::{desktop_state::Dispatch, revoke_input, single_flight::Claim};

// Each worker serves one session. Revocation lasts for the life of this process.
#[test]
fn stopping_a_session_revokes_input_already_queued_on_native_threads() {
    let dispatch = Dispatch::current();
    let queued = Claim::default();
    dispatch.admit().unwrap();
    assert!(Claim::default().begin());

    std::thread::spawn(revoke_input).join().unwrap();

    assert!(!queued.begin());
    assert!(dispatch.check().is_err());
    assert!(dispatch.admit().is_err());
    assert!(dispatch.admit_press(1, 1, 1, || (true, 1)).is_err());
    assert!(Dispatch::current().admit().is_err());

    #[cfg(target_os = "macos")]
    {
        let result = platform_macos::apple_events::run_script(
            "return 1",
            &[],
            std::time::Duration::from_secs(2),
        );
        assert!(matches!(result, Err(error) if error.code == "revoked"));
    }
}
