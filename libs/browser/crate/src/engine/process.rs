//! The process of the browser, from its arguments to its end.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};

use tokio::{
    process::{Child, Command},
    sync::Notify,
};

use crate::{Error, Privacy};

const BUNDLE_PROGRAM: &str = "Contents/MacOS/Kodosi Browser";

pub(super) fn arguments(
    profile: &Path,
    link: &Path,
    system_keychain: bool,
    privacy: &Privacy,
) -> Vec<String> {
    let mut arguments = vec![
        format!("--kodosi-profile={}", profile.display()),
        format!("--kodosi-link={}", link.display()),
        format!("--disable-features={}", features_off(privacy).join(",")),
        "--disable-blink-features=WebAuth".to_owned(),
    ];
    if !privacy.cross_site_cookies {
        arguments.push("--enable-features=ForceThirdPartyCookieBlockingEnabled".to_owned());
    }
    if !system_keychain {
        arguments.extend([
            "--use-mock-keychain".to_owned(),
            "--password-store=basic".to_owned(),
        ]);
    }
    arguments
}

fn features_off(privacy: &Privacy) -> Vec<&'static str> {
    // FedCm crashes Alloy-style CEF 158 via null BrowserWindowInterface (CEF #4373).
    let mut features = vec!["AimEnabled", "FedCm", "PreconnectToSearch"];
    if !privacy.form_predictions {
        features.push("AutofillServerCommunication");
    }
    features
}

pub(super) fn ended(status: std::process::ExitStatus) -> String {
    if status.code() == Some(crate::link::AS_ROOT) {
        "it does not run as root, because Chromium's sandbox needs a normal user. Run Kodosi as a normal user.".to_owned()
    } else {
        format!("the program ended: {status}")
    }
}

/// The process ends with this, and before when this is notified.
pub(super) struct Life(pub(super) Arc<Notify>);

impl Life {
    pub(super) fn of(mut process: Child) -> Self {
        let kill = Arc::<Notify>::default();
        let killed = Arc::clone(&kill);
        tokio::spawn(async move {
            tokio::select! {
                _ = process.wait() => {}
                () = killed.notified() => {}
            }
        });
        Self(kill)
    }
}

impl Drop for Life {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

pub fn engine_executable(engine: &Path) -> PathBuf {
    if cfg!(target_os = "macos")
        && engine
            .extension()
            .is_some_and(|extension| extension == "app")
    {
        engine.join(BUNDLE_PROGRAM)
    } else {
        engine.to_path_buf()
    }
}

pub(super) fn launch(engine: &Path, arguments: &[String]) -> Result<Child, Error> {
    Command::new(engine_executable(engine))
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| Error::Engine(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_that_is_thrown_away_keeps_its_key_out_of_the_system_keychain() {
        for system_keychain in [true, false] {
            let options = arguments(
                Path::new("/p"),
                Path::new("/p/link.json"),
                system_keychain,
                &Privacy::default(),
            );
            for flag in ["--use-mock-keychain", "--password-store=basic"] {
                assert_eq!(options.iter().any(|arg| arg == flag), !system_keychain);
            }
        }
    }
}
