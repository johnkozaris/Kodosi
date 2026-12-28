//! The process of the browser, from its arguments to its end.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};

use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader},
    net::TcpListener,
    process::{Child, ChildStderr, Command},
    sync::Notify,
};

use crate::{
    Error, Privacy,
    socket::{self, Connection, Socket},
};

const BUNDLE_PROGRAM: &str = "Contents/MacOS/Kodosi Browser";
const MOST_STARTUP_OUTPUT: u64 = 1024 * 1024;

fn arguments(
    profile: &Path,
    link: &Path,
    debug_port: u16,
    system_keychain: bool,
    privacy: &Privacy,
) -> Vec<String> {
    let mut arguments = vec![
        format!("--kodosi-profile={}", profile.display()),
        format!("--kodosi-link={}", link.display()),
        format!("--kodosi-debug-port={debug_port}"),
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

fn ended(status: std::process::ExitStatus) -> String {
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

pub(super) async fn launch(
    engine: &Path,
    profile: &Path,
    system_keychain: bool,
    privacy: &Privacy,
) -> Result<(Child, Connection, Connection), Error> {
    let socket = Socket::open().await?;
    let link = profile.join("link.json");
    socket.write_address(&link).await?;
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await?
        .local_addr()?
        .port();
    let mut process = Command::new(engine_executable(engine))
        .args(arguments(profile, &link, port, system_keychain, privacy))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| Error::Engine(error.to_string()))?;
    let output = process
        .stderr
        .take()
        .ok_or_else(|| Error::Engine("the browser has no error output".to_owned()))?;
    let connections = async { tokio::try_join!(socket.connected(), devtools(output, port)) };
    let (link, devtools) = tokio::select! {
        status = process.wait() => return Err(Error::Engine(ended(status?))),
        result = tokio::time::timeout(super::START_LIMIT, connections) =>
            result.map_err(|_| Error::Engine("the browser did not connect".to_owned()))??,
    };
    Ok((process, link, devtools))
}

async fn devtools(output: ChildStderr, port: u16) -> Result<Connection, Error> {
    let mut output = BufReader::new(output);
    let mut startup = (&mut output).take(MOST_STARTUP_OUTPUT);
    let mut line = Vec::new();
    while startup.read_until(b'\n', &mut line).await? > 0 {
        if line.ends_with(b"\n")
            && let Ok(text) = std::str::from_utf8(&line)
            && let Some((peer, address)) = debug_address(text, port)
        {
            // Keep draining Chromium's diagnostics while the browser runs.
            tokio::spawn(async move { tokio::io::copy(&mut output, &mut tokio::io::sink()).await });
            return socket::devtools(peer, address).await;
        }
        line.clear();
    }
    if startup.limit() == 0 {
        return Err(Error::Engine(
            "the browser did not report its debug address".to_owned(),
        ));
    }
    // stderr can close before the exit status is available. The caller waits for
    // that status and enforces the startup timeout for both connections.
    std::future::pending().await
}

/// Another program could bind the port first. Only use the address Chromium reports on stderr.
fn debug_address(line: &str, port: u16) -> Option<(SocketAddr, &str)> {
    let address = line.trim().strip_prefix("DevTools listening on ")?;
    let (host, id) = address
        .strip_prefix("ws://")?
        .split_once("/devtools/browser/")?;
    let peer = host.parse::<SocketAddr>().ok()?;
    (peer.port() == port
        && matches!(
            peer.ip(),
            IpAddr::V4(Ipv4Addr::LOCALHOST) | IpAddr::V6(Ipv6Addr::LOCALHOST)
        )
        && !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'))
    .then_some((peer, address))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_browser_address_on_the_selected_loopback_port_is_accepted() {
        for host in ["127.0.0.1", "[::1]"] {
            let peer = format!("{host}:34387");
            let address =
                format!("ws://{peer}/devtools/browser/e81b9d87-9ad6-4c2b-8509-7f09dc467d48");
            let line = format!("DevTools listening on {address}\r\n");
            assert_eq!(
                debug_address(&line, 34387),
                Some((peer.parse().unwrap(), address.as_str()))
            );
            assert_eq!(debug_address(&line, 34388), None);
        }
        for other in [
            "DevTools listening on ws://10.0.0.1:34387/devtools/browser/e81b9d87",
            "DevTools listening on ws://127.0.0.1:34387/devtools/page/e81b9d87",
            "DevTools listening on ws://127.0.0.1:34387/devtools/browser/e81b9d87?x=1",
            "DevTools listening on ws://127.0.0.1:34387/devtools/browser/",
            "[WARNING] ws://127.0.0.1:34387/devtools/browser/e81b9d87",
        ] {
            assert_eq!(debug_address(other, 34387), None, "{other}");
        }
    }

    #[test]
    fn a_profile_that_is_thrown_away_keeps_its_key_out_of_the_system_keychain() {
        for system_keychain in [true, false] {
            let options = arguments(
                Path::new("/p"),
                Path::new("/p/link.json"),
                9000,
                system_keychain,
                &Privacy::default(),
            );
            for flag in ["--use-mock-keychain", "--password-store=basic"] {
                assert_eq!(options.iter().any(|arg| arg == flag), !system_keychain);
            }
        }
    }
}
