//! Gets the browser engine: a signed feed names it, and only a newer one takes the place of the one
//! that is here.

use std::{
    collections::HashMap,
    io,
    mem::DropGuard,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use aws_lc_rs::{
    digest::{Context, SHA256},
    signature::{ED25519, ML_DSA_65, UnparsedPublicKey},
};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use tokio::{
    io::AsyncWriteExt as _,
    sync::{Mutex, OwnedMutexGuard, watch},
};

use crate::{text::Text, web::read_bounded};

const LINK: u32 = shared_browser::link::VERSION;
const FEEDS: &str = "https://updates.kodosi.com/browser";
const FEED_KEY: &str = "6eh21KvaRNcq4kfPMxINLLm+OsMXLgIT6VWfYlU3fow=";
const MOST_FEED: usize = 64 * 1024;
const MOST_ARCHIVE: u64 = 1024 * 1024 * 1024;
const LOOK_LIMIT: Duration = Duration::from_secs(30);
const CURRENT: &str = "current.json";
const ARCHIVE: &str = "engine.tar.gz";

fn no_engine() -> Text {
    text!("Kodosi could not get its browser. Check the network and open it again.")
}

fn not_for_this_computer() -> Text {
    text!("Kodosi has no browser for this computer yet.")
}

#[derive(Debug, Deserialize)]
struct Feed {
    version: String,
    link: u32,
    engines: HashMap<String, Engine>,
}

#[derive(Debug, Deserialize)]
struct Engine {
    url: String,
    sha256: String,
    program: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Current {
    version: String,
    program: String,
    link: u32,
}

pub(super) struct Installer {
    engines: PathBuf,
    /// One installation at a time.
    exclusive: Arc<Mutex<()>>,
    getting: watch::Sender<Option<u8>>,
}

impl Installer {
    pub(super) fn new(engines: PathBuf) -> Self {
        Self {
            engines,
            exclusive: Arc::default(),
            getting: watch::Sender::new(None),
        }
    }

    pub(super) fn getting(&self) -> watch::Receiver<Option<u8>> {
        self.getting.subscribe()
    }

    pub(super) async fn version(&self) -> Option<String> {
        Some(installed(&self.engines).await?.0)
    }

    /// The engine that is here, or else the newest one. Says whether it is the newest.
    pub(super) async fn program(&self) -> Result<(PathBuf, bool), Text> {
        let exclusive = Arc::clone(&self.exclusive).lock_owned().await;
        match installed(&self.engines).await {
            Some((version, program)) => {
                remove_others(&self.engines, &version).await;
                Ok((program, false))
            }
            None => Ok((self.install(exclusive).await?, true)),
        }
    }

    pub(super) async fn newest(&self) -> Result<PathBuf, Text> {
        let exclusive = Arc::clone(&self.exclusive).lock_owned().await;
        self.install(exclusive).await
    }

    async fn install(&self, exclusive: OwnedMutexGuard<()>) -> Result<PathBuf, Text> {
        let _told = DropGuard::new(&self.getting, |getting| {
            getting.send_replace(None);
        });
        let client = reqwest::Client::builder()
            .connect_timeout(LOOK_LIMIT)
            .read_timeout(LOOK_LIMIT)
            .build()
            .map_err(|_| no_engine())?;
        let feed = feed(&client).await?;
        if let Some(program) = kept(&self.engines, &feed.version).await {
            return Ok(program);
        }
        let engine = feed
            .engines
            .get(&platform())
            .ok_or_else(not_for_this_computer)?;
        let engines = self.engines.clone();
        let stage = on_disk(move || {
            std::fs::create_dir_all(&engines)?;
            tempfile::Builder::new()
                .suffix(".noindex")
                .tempdir_in(engines)
        })
        .await?;
        let archive = stage.path().join(ARCHIVE);
        download(&client, engine, &archive, &self.getting).await?;
        let current = Current {
            version: feed.version,
            program: engine.program.clone(),
            link: LINK,
        };
        let engines = self.engines.clone();
        on_disk(move || {
            // This goes on when nobody waits for it any more, so it keeps others out itself.
            let _exclusive = exclusive;
            activate(&engines, stage.path(), &current)
        })
        .await
    }
}

async fn on_disk<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, Text> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(io::Error::other)
        .flatten()
        .map_err(|_| no_engine())
}

fn platform() -> String {
    let system = match std::env::consts::OS {
        "macos" => "mac",
        other => other,
    };
    let machine = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        _ => "x64",
    };
    format!("{system}-{machine}")
}

fn folder_of(version: &str) -> String {
    format!("{version}.noindex")
}

fn usable(file: std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if file.permissions().mode() & 0o100 == 0 {
            return false;
        }
    }
    file.is_file() && file.len() > 0
}

async fn installed(engines: &Path) -> Option<(String, PathBuf)> {
    let text = tokio::fs::read(engines.join(CURRENT)).await.ok()?;
    let current: Current = serde_json::from_slice(&text).ok()?;
    let program = engines
        .join(folder_of(&current.version))
        .join(&current.program);
    (current.link == LINK
        && tokio::fs::metadata(shared_browser::engine_executable(&program))
            .await
            .is_ok_and(usable))
    .then_some((current.version, program))
}

/// A valid signature does not prove freshness, so the update site could replay an older feed.
async fn kept(engines: &Path, offered: &str) -> Option<PathBuf> {
    let (version, program) = installed(engines).await?;
    (!newer(offered, &version)).then_some(program)
}

fn newer(offered: &str, installed: &str) -> bool {
    order(offered) > order(installed)
}

fn order(version: &str) -> Option<(Vec<u64>, Vec<u64>)> {
    let (chromium, browser) = version.split_once('-')?;
    let fields = |part: &str| {
        part.split('.')
            .map(|field| field.parse().ok())
            .collect::<Option<Vec<u64>>>()
    };
    Some((fields(browser)?, fields(chromium)?))
}

async fn feed(client: &reqwest::Client) -> Result<Feed, Text> {
    let address = format!("{FEEDS}/{LINK}/engine.json");
    let bytes = get(client, &address).await?;
    let signature = get(client, &format!("{address}.sig")).await?;
    let text = std::str::from_utf8(&signature).map_err(|_| no_engine())?;
    check_signature(&bytes, text.trim())?;
    read_feed(&bytes)
}

/// The signature does not cover the feed's URL, so the signed `link` field identifies the feed.
fn read_feed(bytes: &[u8]) -> Result<Feed, Text> {
    let feed: Feed = serde_json::from_slice(bytes).map_err(|_| no_engine())?;
    if feed.link == LINK {
        Ok(feed)
    } else {
        Err(not_for_this_computer())
    }
}

async fn get(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, Text> {
    let response = client
        .get(url)
        .timeout(LOOK_LIMIT)
        .send()
        .await
        .map_err(|_| no_engine())?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(not_for_this_computer());
    }
    let response = response.error_for_status().map_err(|_| no_engine())?;
    read_bounded(response, MOST_FEED)
        .await
        .map_err(|_| no_engine())
}

fn check_signature(feed: &[u8], signature: &str) -> Result<(), Text> {
    check_signature_with_key(feed, signature, FEED_KEY)
}

fn check_signature_with_key(feed: &[u8], signature: &str, key_b64: &str) -> Result<(), Text> {
    let decode = |text: &str| base64::engine::general_purpose::STANDARD.decode(text);
    let key = decode(key_b64).map_err(|_| no_engine())?;
    let signature = decode(signature).map_err(|_| no_engine())?;
    match key.len() {
        32 => UnparsedPublicKey::new(&ED25519, key)
            .verify(feed, &signature)
            .map_err(|_| no_engine()),
        1952 => UnparsedPublicKey::new(&ML_DSA_65, key)
            .verify(feed, &signature)
            .map_err(|_| no_engine()),
        _ => Err(no_engine()),
    }
}

async fn download(
    client: &reqwest::Client,
    engine: &Engine,
    to: &Path,
    getting: &watch::Sender<Option<u8>>,
) -> Result<(), Text> {
    let mut response = client
        .get(&engine.url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| no_engine())?;
    let total = response.content_length().unwrap_or(0);
    if total > MOST_ARCHIVE {
        return Err(no_engine());
    }
    let mut file = tokio::fs::File::create(to).await.map_err(|_| no_engine())?;
    let mut digest = Context::new(&SHA256);
    let mut got: u64 = 0;
    while let Some(part) = response.chunk().await.map_err(|_| no_engine())? {
        got += part.len() as u64;
        if got > MOST_ARCHIVE {
            return Err(no_engine());
        }
        digest.update(&part);
        file.write_all(&part).await.map_err(|_| no_engine())?;
        let percent = (got * 100)
            .checked_div(total)
            .and_then(|percent| u8::try_from(percent).ok());
        getting.send_if_modified(|told| {
            percent.is_some() && std::mem::replace(told, percent) != percent
        });
    }
    file.flush().await.map_err(|_| no_engine())?;
    let found = crate::hex::hex(digest.finish().as_ref());
    (found == engine.sha256).ok_or_else(no_engine)
}

fn activate(engines: &Path, stage: &Path, current: &Current) -> io::Result<PathBuf> {
    let unpacking = stage.join("unpacked");
    let archive = std::fs::File::open(stage.join(ARCHIVE))?;
    tar::Archive::new(flate2::read::GzDecoder::new(archive)).unpack(&unpacking)?;
    let binary = shared_browser::engine_executable(&unpacking.join(&current.program));
    if !usable(std::fs::metadata(binary)?) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let folder = engines.join(folder_of(&current.version));
    let marker = serde_json::to_vec(current)?;
    if folder.try_exists()? {
        std::fs::rename(&folder, stage.join("previous"))?;
    }
    std::fs::rename(unpacking, &folder)?;
    kodosi_os::fs::write_private(&engines.join(CURRENT), &marker)?;
    Ok(folder.join(&current.program))
}

async fn remove_others(engines: &Path, version: &str) {
    let Ok(mut entries) = tokio::fs::read_dir(engines).await else {
        return;
    };
    let current = folder_of(version);
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        if name == *current || name == CURRENT {
            continue;
        }
        if entry.path().is_dir() {
            drop(tokio::fs::remove_dir_all(entry.path()).await);
        } else {
            drop(tokio::fs::remove_file(entry.path()).await);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn no_engine_comes_from_an_unsigned_a_foreign_or_an_earlier_feed() {
        let wrong = base64::engine::general_purpose::STANDARD.encode([7_u8; 64]);
        assert!(check_signature(br#"{"version":"1"}"#, &wrong).is_err());

        let feed = |link: u32| {
            serde_json::json!({ "version": "1.2", "link": link, "engines": {} }).to_string()
        };
        assert!(read_feed(feed(LINK).as_bytes()).is_ok());
        assert!(read_feed(feed(LINK + 1).as_bytes()).is_err());

        let folder = tempfile::tempdir().unwrap();
        let version = "156.0.8078.96-0.1.3";
        let program = folder.path().join(folder_of(version)).join("bin/chrome");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, b"program").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let current =
            serde_json::json!({ "version": version, "program": "bin/chrome", "link": LINK });
        std::fs::write(folder.path().join(CURRENT), current.to_string()).unwrap();
        for (offered, keeps) in [
            ("156.0.8078.80-0.1.2", true),
            ("157.0.7000.1-0.1.2", true),
            (version, true),
            ("156.0.8078.80-0.1.4", false),
        ] {
            let kept = kept(folder.path(), offered).await;
            assert_eq!(kept.is_some(), keeps, "{offered}");
        }
    }

    #[test]
    fn browser_engine_feed_verifies_ml_dsa_65_and_rejects_tampering_or_foreign_key() {
        use aws_lc_rs::signature::{KeyPair as _, ML_DSA_65_SIGNING, PqdsaKeyPair};

        let signer = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let other = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let body = br#"{"version":"156.0-0.2.0","link":12,"engines":{}}"#;
        let mut sig = vec![0_u8; ML_DSA_65_SIGNING.signature_len()];
        let len = signer.sign(body, &mut sig).unwrap();
        sig.truncate(len);

        let key_b64 =
            base64::engine::general_purpose::STANDARD.encode(signer.public_key().as_ref());
        let other_b64 =
            base64::engine::general_purpose::STANDARD.encode(other.public_key().as_ref());
        let sig_b64 = base64::engine::general_purpose::STANDARD.encode(&sig);

        assert!(check_signature_with_key(body, &sig_b64, &key_b64).is_ok());
        assert!(
            check_signature_with_key(br#"{"version":"156.0-0.2.1"}"#, &sig_b64, &key_b64).is_err()
        );
        assert!(check_signature_with_key(body, &sig_b64, &other_b64).is_err());
    }
}
