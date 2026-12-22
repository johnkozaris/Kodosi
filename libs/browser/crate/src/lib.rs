pub mod adblock;
pub mod link;
mod message;

pub use message::{
    Adblock, Chooser, Dialog, DialogKind, Download, Menu, MenuContext, MenuItem, Pointer, State,
    Tab, Viewer,
};

#[cfg(feature = "host")]
mod devtools;
#[cfg(feature = "host")]
mod driver;
#[cfg(feature = "host")]
mod engine;
#[cfg(feature = "host")]
mod input;
#[cfg(feature = "host")]
mod page;
#[cfg(feature = "host")]
mod sign_ins;
#[cfg(feature = "host")]
mod socket;
#[cfg(feature = "host")]
mod window;

#[cfg(feature = "host")]
pub use driver::Driver;
#[cfg(feature = "host")]
pub use engine::engine_executable;
#[cfg(feature = "host")]
pub use host::{
    Browsers, Error, Place, Privacy, SavePrivacy, Settings, profile_cache, remove_profile_dir,
};
#[cfg(feature = "host")]
pub use page::HostPage;
#[cfg(feature = "host")]
pub use sign_ins::{CopyError, SignInSource, SignIns, copied_sites, sign_in_sources};
#[cfg(feature = "host")]
pub use window::{Pipe, Window, WindowEnd};

#[cfg(feature = "host")]
mod host {
    use std::{
        collections::HashMap,
        io,
        path::{Path, PathBuf},
        sync::{Arc, PoisonError, RwLock},
    };

    use serde::{Deserialize, Serialize};
    use tokio::sync::{Mutex, OwnedRwLockReadGuard, watch};

    use crate::{
        adblock::MOST_EXCLUDED_HOSTS,
        engine::Engine,
        link::ToEngine,
        message::Adblock,
        page::HostPage,
        sign_ins::{self, CopyError, SignIns},
        window::Window,
    };

    pub type SavePrivacy = Arc<dyn Fn(Privacy) + Send + Sync>;

    #[derive(Debug, thiserror::Error)]
    pub enum Error {
        #[error("The browser did not start: {0}")]
        Engine(String),
        #[error("{0}")]
        InvalidParameters(String),
        #[error("The browser stopped.")]
        Stopped,
        #[error("The message of the browser is not valid.")]
        Malformed,
        #[error(transparent)]
        Io(#[from] io::Error),
    }

    #[derive(Clone)]
    pub struct Settings {
        pub engine: PathBuf,
        pub profiles: PathBuf,
        pub system_keychain: bool,
        pub privacy: Privacy,
        pub on_privacy: Option<SavePrivacy>,
    }

    const fn default_adblock() -> bool {
        true
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Privacy {
        #[serde(default)]
        pub form_predictions: bool,
        #[serde(default)]
        pub cross_site_cookies: bool,
        #[serde(default = "default_adblock")]
        pub adblock: bool,
        #[serde(default)]
        pub excluded_hosts: Vec<String>,
    }

    impl Default for Privacy {
        fn default() -> Self {
            Self {
                form_predictions: false,
                cross_site_cookies: false,
                adblock: true,
                excluded_hosts: Vec::new(),
            }
        }
    }

    impl Privacy {
        pub fn normalized(mut self) -> Self {
            self.excluded_hosts = crate::adblock::normalize_hosts(self.excluded_hosts);
            self
        }

        pub fn needs_restart(&self, other: &Self) -> bool {
            self.form_predictions != other.form_predictions
                || self.cross_site_cookies != other.cross_site_cookies
        }
    }

    impl Privacy {
        /// What a browser has to know of it while it runs.
        pub(crate) fn command(&self) -> ToEngine {
            ToEngine::Adblock {
                enabled: self.adblock,
                excluded: self.excluded_hosts.clone(),
            }
        }

        pub(crate) fn state_for(&self, address: Option<&str>) -> Adblock {
            let host = address.and_then(crate::adblock::page_host);
            let excluded =
                host.is_some_and(|host| self.excluded_hosts.binary_search(&host).is_ok());
            Adblock {
                enabled: self.adblock,
                paused: self.adblock && excluded,
            }
        }

        fn block_on(&mut self, site: &str, blocked: bool) -> bool {
            let Some(host) = crate::adblock::normalize_host(site) else {
                return false;
            };
            match self.excluded_hosts.binary_search(&host) {
                Ok(at) if blocked => drop(self.excluded_hosts.remove(at)),
                Err(at) if !blocked && self.excluded_hosts.len() < MOST_EXCLUDED_HOSTS => {
                    self.excluded_hosts.insert(at, host);
                }
                _ => return false,
            }
            true
        }
    }

    /// What someone chose about privacy. Each window hears when it changes.
    pub(crate) struct Blocker {
        privacy: watch::Sender<Privacy>,
        save: Option<SavePrivacy>,
    }

    impl Blocker {
        pub(crate) fn new(privacy: Privacy, save: Option<SavePrivacy>) -> Self {
            Self {
                privacy: watch::Sender::new(privacy.normalized()),
                save,
            }
        }

        fn privacy(&self) -> Privacy {
            self.privacy.borrow().clone()
        }

        pub(crate) fn watch(&self) -> watch::Receiver<Privacy> {
            self.privacy.subscribe()
        }

        /// Blocks everywhere, or on one site. Says no if that was so before.
        pub(crate) fn change(&self, site: Option<&str>, blocked: bool) -> bool {
            let changed = self.privacy.send_if_modified(|privacy| match site {
                Some(site) => privacy.block_on(site, blocked),
                None => std::mem::replace(&mut privacy.adblock, blocked) != blocked,
            });
            if changed && let Some(save) = &self.save {
                save(self.privacy());
            }
            changed
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Place {
        pub profile: String,
        pub window: String,
        pub address: String,
        pub folder: PathBuf,
        pub shared: bool,
    }

    pub struct Browsers {
        program: RwLock<PathBuf>,
        profiles: PathBuf,
        system_keychain: bool,
        blocker: Arc<Blocker>,
        /// Shared profiles keep their own list of sites, which nobody saves.
        shared_blockers: Mutex<HashMap<String, Arc<Blocker>>>,
        engines: Mutex<HashMap<String, Arc<Engine>>>,
        windows: Mutex<HashMap<(String, String), Window>>,
    }

    impl Browsers {
        pub fn new(settings: Settings) -> Self {
            Self {
                program: RwLock::new(settings.engine),
                profiles: settings.profiles,
                system_keychain: settings.system_keychain,
                blocker: Arc::new(Blocker::new(settings.privacy, settings.on_privacy)),
                shared_blockers: Mutex::default(),
                engines: Mutex::default(),
                windows: Mutex::default(),
            }
        }

        pub fn privacy(&self) -> Privacy {
            self.blocker.privacy()
        }

        async fn blocker_of(&self, profile: &str, shared: bool) -> Arc<Blocker> {
            if !shared {
                return Arc::clone(&self.blocker);
            }
            let mut blockers = self.shared_blockers.lock().await;
            let blocker = blockers.entry(profile.to_owned()).or_insert_with(|| {
                let own = Privacy {
                    excluded_hosts: Vec::new(),
                    ..self.blocker.privacy()
                };
                Arc::new(Blocker::new(own, None))
            });
            Arc::clone(blocker)
        }

        pub async fn open(&self, place: Place) -> Result<Window, Error> {
            let key = (place.profile.clone(), place.window.clone());
            let mut windows = self.windows.lock().await;
            windows.retain(|_, window| window.is_open());
            if let Some(window) = windows.get(&key) {
                return Ok(window.clone());
            }
            let blocker = self.blocker_of(&place.profile, place.shared).await;
            let (engine, _opening) = self.engine(&place.profile, &blocker).await?;
            let window = crate::window::open(engine, &place.address, place.folder, blocker)?;
            windows.insert(key, window.clone());
            drop(windows);
            Ok(window)
        }

        pub async fn remove_window(&self, profile: &str, window: &str) {
            let mut windows = self.windows.lock().await;
            windows.remove(&(profile.to_owned(), window.to_owned()));
            windows.retain(|_, existing| existing.is_open());
        }

        async fn engine(
            &self,
            profile: &str,
            blocker: &Blocker,
        ) -> Result<(Arc<Engine>, OwnedRwLockReadGuard<()>), Error> {
            let mut engines = self.engines.lock().await;
            if let Some(engine) = engines.get(profile) {
                let using = engine.acquire().await;
                if !engine.is_stopped() {
                    return Ok((Arc::clone(engine), using));
                }
            }
            let program = self
                .program
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let engine = Engine::start(
                &program,
                &self.profiles,
                profile,
                self.system_keychain,
                &blocker.privacy(),
            )
            .await?;
            let using = engine.acquire().await;
            engines.insert(profile.to_owned(), Arc::clone(&engine));
            drop(engines);
            Ok((engine, using))
        }

        pub fn use_engine(&self, program: PathBuf) {
            *self.program.write().unwrap_or_else(PoisonError::into_inner) = program;
        }

        pub async fn use_privacy(&self, privacy: Privacy) {
            let privacy = privacy.normalized();
            let earlier = self.blocker.privacy.send_replace(privacy.clone());
            if !earlier.needs_restart(&privacy) {
                for blocker in self.shared_blockers.lock().await.values() {
                    blocker.change(None, privacy.adblock);
                }
                return;
            }
            let mut windows = self.windows.lock().await;
            let mut engines = self.engines.lock().await;
            let mut shared_blockers = self.shared_blockers.lock().await;
            for window in windows.values() {
                window.restart().await;
            }
            windows.clear();
            drop(windows);
            for engine in engines.values() {
                engine.stop().await;
            }
            engines.clear();
            shared_blockers.clear();
        }

        pub async fn host_page(
            &self,
            profile: &str,
            shared: bool,
            folder: PathBuf,
            (width, height): (u32, u32),
            script: &str,
        ) -> Result<HostPage, Error> {
            let blocker = self.blocker_of(profile, shared).await;
            let (engine, opening) = self.engine(profile, &blocker).await?;
            let page = HostPage::open(Arc::clone(&engine), folder, width, height, script).await;
            drop(opening);
            if page.is_err() {
                engine.stop_if_idle().await;
            }
            page
        }

        pub async fn add_sign_ins(
            &self,
            profile: &str,
            sign_ins: SignIns,
        ) -> Result<usize, CopyError> {
            let (engine, using) = self.engine(profile, &self.blocker).await?;
            let folder = self.profiles.join(profile);
            let added = sign_ins::add(&engine.devtools, &folder, sign_ins).await;
            drop(using);
            engine.stop_if_idle().await;
            added
        }

        pub async fn remove_copied_sign_ins(&self, profile: &str) -> Result<usize, CopyError> {
            let (engine, using) = self.engine(profile, &self.blocker).await?;
            let folder = self.profiles.join(profile);
            let removed = sign_ins::remove(&engine.devtools, &folder).await;
            drop(using);
            engine.stop_if_idle().await;
            removed
        }

        pub async fn remove_profile(&self, profile: &str) -> Result<(), Error> {
            // Until its folder is gone, nobody can open the profile again.
            let mut windows = self.windows.lock().await;
            let mut engines = self.engines.lock().await;
            let ends = windows.extract_if(|(owner, _), _| owner == profile);
            for (_, window) in ends.collect::<Vec<_>>() {
                window.close().await;
            }
            if let Some(engine) = engines.remove(profile) {
                engine.stop().await;
            }
            self.shared_blockers.lock().await.remove(profile);
            remove_profile_dir(&self.profiles.join(profile)).await?;
            Ok(())
        }

        pub async fn close(&self) {
            let windows = std::mem::take(&mut *self.windows.lock().await);
            for window in windows.values() {
                window.close().await;
            }
            let engines = std::mem::take(&mut *self.engines.lock().await);
            for engine in engines.values() {
                engine.stop().await;
            }
            self.shared_blockers.lock().await.clear();
        }
    }

    /// Chromium mirrors caches for profiles under the OS config folder into the OS cache folder
    /// (`~/Library/Caches` on macOS, `$XDG_CACHE_HOME` / `~/.cache` on Linux).
    #[cfg(unix)]
    pub fn profile_cache(path: &Path) -> Option<PathBuf> {
        let dirs = directories::BaseDirs::new()?;
        profile_cache_in(path, dirs.config_dir(), dirs.cache_dir())
    }

    #[cfg(not(unix))]
    pub fn profile_cache(_path: &Path) -> Option<PathBuf> {
        None
    }

    pub async fn remove_profile_dir(path: &Path) -> io::Result<()> {
        remove_profile_dir_with(path, profile_cache(path).as_deref()).await
    }

    async fn remove_profile_dir_with(path: &Path, cache: Option<&Path>) -> io::Result<()> {
        remove_dir_if_present(path).await?;
        if let Some(cache) = cache {
            remove_dir_if_present(cache).await?;
        }
        Ok(())
    }

    async fn remove_dir_if_present(path: &Path) -> io::Result<()> {
        match tokio::fs::remove_dir_all(path).await {
            Err(problem) if problem.kind() != io::ErrorKind::NotFound => Err(problem),
            _ => Ok(()),
        }
    }

    #[cfg(any(unix, test))]
    fn profile_cache_in(path: &Path, config: &Path, cache: &Path) -> Option<PathBuf> {
        use std::path::Component;

        if config == cache {
            return None;
        }
        let relative = path.strip_prefix(config).ok().or_else(|| {
            let real = std::fs::canonicalize(config).ok()?;
            path.strip_prefix(&real).ok()
        })?;
        let mut components = relative.components();
        let first = components.next()?;
        if !matches!(first, Component::Normal(_))
            || components.any(|component| !matches!(component, Component::Normal(_)))
        {
            return None;
        }
        let candidate = cache.join(relative);
        (candidate != path).then_some(candidate)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn profile_cache_maps_nested_profiles_and_refuses_unsafe_paths() {
            let config = Path::new("/home/ana/Library/Application Support");
            let cache = Path::new("/home/ana/Library/Caches");
            assert_eq!(
                profile_cache_in(
                    &config.join("kodosi/browser/profiles/person"),
                    config,
                    cache
                ),
                Some(cache.join("kodosi/browser/profiles/person"))
            );
            assert_eq!(profile_cache_in(config, config, cache), None);
            assert_eq!(
                profile_cache_in(&config.join("kodosi/../other"), config, cache),
                None
            );
            assert_eq!(
                profile_cache_in(Path::new("/tmp/isolated/profiles/person"), config, cache),
                None
            );
            assert_eq!(
                profile_cache_in(
                    &config.join("kodosi/browser/profiles/person"),
                    config,
                    config
                ),
                None
            );
        }

        #[tokio::test]
        async fn removing_a_profile_also_clears_its_mirrored_cache() {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("Application Support");
            let caches = root.path().join("Caches");
            let profile = config.join("kodosi/browser/profiles/person");
            let mirror = profile_cache_in(&profile, &config, &caches).unwrap();
            std::fs::create_dir_all(profile.join("Default")).unwrap();
            std::fs::write(profile.join("Default/Cookies"), b"secret").unwrap();
            std::fs::create_dir_all(mirror.join("Default/Cache")).unwrap();
            std::fs::write(mirror.join("Default/Cache/entry"), b"cached").unwrap();

            remove_profile_dir_with(&profile, Some(&mirror))
                .await
                .unwrap();
            assert!(!profile.exists());
            assert!(!mirror.exists());

            std::fs::create_dir_all(mirror.join("Default/Cache")).unwrap();
            std::fs::write(mirror.join("Default/Cache/entry"), b"leftover").unwrap();
            remove_profile_dir_with(&profile, Some(&mirror))
                .await
                .unwrap();
            assert!(!mirror.exists());
        }
    }
}
