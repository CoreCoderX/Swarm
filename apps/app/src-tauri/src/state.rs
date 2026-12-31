//! Process-wide application state: the running core actor and its data folder.
//!
//! The Tauri shell owns no business logic; it opens the SQLite store and the
//! embedded engine under the app data folder (or `SWARM_DATA_DIR` when set for
//! isolated verification), builds the engine configuration from persisted
//! settings, and starts the core actor.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use swarm_core::{
    Core, CoreError, CoreOptions, DesktopSettings, SystemClock, engine_config_from_settings,
};
use swarm_domain::{AppError, InfoHash};
use swarm_engine::{LibrqbitEngine, TorrentEngine};
use swarm_ipc::torrent::core_error;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
use swarm_store::DesktopSecretStore;
use swarm_store::{SecretStore, SqliteStore, Store};
use tauri_plugin_player_android::Player;
use tauri_plugin_player_windows::WindowsPlayer;
use tokio::sync::watch;
use tracing::warn;

use crate::desktop::ShellDesktop;
use crate::update::{UnsupportedBackend, UpdateBackend, UpdateController};

/// Last client viewport reported over IPC.
///
/// `None` means every row (before the UI reports its first viewport). The
/// forwarder uses this to limit statistics updates to visible rows while still
/// forwarding structural changes for the full list.
pub struct ViewportState {
    sender: watch::Sender<Option<Arc<[InfoHash]>>>,
}

impl ViewportState {
    /// Creates a state with the all-rows default.
    #[must_use]
    pub fn new() -> Self {
        let (sender, _receiver) = watch::channel(None);
        Self { sender }
    }

    /// Stores a validated viewport, notifying subscribers only on change.
    pub fn set(&self, hashes: Option<Arc<[InfoHash]>>) {
        self.sender.send_if_modified(|current| {
            if current.as_deref() == hashes.as_deref() {
                false
            } else {
                *current = hashes;
                true
            }
        });
    }

    /// Subscribes to viewport changes for one stream forwarder.
    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<Option<Arc<[InfoHash]>>> {
        self.sender.subscribe()
    }
}

impl Default for ViewportState {
    fn default() -> Self {
        Self::new()
    }
}

/// Shared state managed by Tauri and cloned into commands.
pub struct AppState {
    core: Arc<Core>,
    data_dir: PathBuf,
    player: Option<Arc<Player<tauri::Wry>>>,
    windows_player: Option<Arc<WindowsPlayer>>,
    desktop: Arc<ShellDesktop>,
    update: Arc<UpdateController>,
    viewport: ViewportState,
}

impl AppState {
    /// Opens the store, starts the engine with persisted settings, and starts
    /// the core actor under `data_dir`.
    ///
    /// # Errors
    ///
    /// Returns an [`AppError`] envelope when a directory cannot be created,
    /// the store or engine cannot start, or core startup reconciliation fails.
    pub async fn start(data_dir: impl AsRef<Path>) -> Result<Self, AppError> {
        Self::start_inner(
            data_dir.as_ref(),
            None,
            None,
            Arc::new(UnsupportedBackend::default()),
        )
        .await
    }

    /// Opens the store, starts the engine with persisted settings, and starts
    /// the core actor under `data_dir` with the given update backend.
    ///
    /// # Errors
    ///
    /// Returns an [`AppError`] envelope when a directory cannot be created,
    /// the store or engine cannot start, or core startup reconciliation fails.
    pub async fn start_with_updater(
        data_dir: impl AsRef<Path>,
        updater: Arc<dyn UpdateBackend>,
    ) -> Result<Self, AppError> {
        Self::start_inner(data_dir.as_ref(), None, None, updater).await
    }

    /// Opens the store, starts the engine with persisted settings, and starts
    /// the core actor under `data_dir` with an optional native player backend.
    ///
    /// The Android shell injects the Media3 backend; desktop passes `None` so
    /// playback uses the Tier 1 UI player and the shell's external launcher.
    ///
    /// # Errors
    ///
    /// Returns an [`AppError`] envelope when a directory cannot be created,
    /// the store or engine cannot start, or core startup reconciliation fails.
    pub async fn start_with_player(
        data_dir: impl AsRef<Path>,
        player: Option<Arc<Player<tauri::Wry>>>,
    ) -> Result<Self, AppError> {
        Self::start_inner(
            data_dir.as_ref(),
            player,
            None,
            Arc::new(UnsupportedBackend::default()),
        )
        .await
    }

    /// Opens the store, starts the engine with persisted settings, and starts
    /// the core actor under `data_dir` with an optional Windows libmpv backend.
    ///
    /// The Windows shell passes `None` when `libmpv-2.dll` is unavailable so
    /// playback falls back to the Tier 1 UI player.
    ///
    /// # Errors
    ///
    /// Returns an [`AppError`] envelope when a directory cannot be created,
    /// the store or engine cannot start, or core startup reconciliation fails.
    pub async fn start_with_windows_player(
        data_dir: impl AsRef<Path>,
        windows_player: Option<Arc<WindowsPlayer>>,
        updater: Arc<dyn UpdateBackend>,
    ) -> Result<Self, AppError> {
        Self::start_inner(data_dir.as_ref(), None, windows_player, updater).await
    }

    async fn start_inner(
        data_dir: &Path,
        player: Option<Arc<Player<tauri::Wry>>>,
        windows_player: Option<Arc<WindowsPlayer>>,
        updater: Arc<dyn UpdateBackend>,
    ) -> Result<Self, AppError> {
        let data_dir = data_dir.to_path_buf();
        let downloads_default = default_download_root();
        std::fs::create_dir_all(&data_dir).map_err(|_| AppError::internal("create_data_dir"))?;
        let db_path = data_dir.join("swarm.sqlite3");
        let store: Arc<dyn Store> = Arc::new(
            SqliteStore::open(&db_path)
                .await
                .map_err(|error| core_error(&CoreError::Store(error)))?,
        );
        let settings = Core::load_settings(store.clone())
            .await
            .map_err(|error| core_error(&error))?;
        let desktop_settings = settings.desktop;
        let download_root = settings
            .paths
            .download_root
            .clone()
            .unwrap_or(downloads_default);
        std::fs::create_dir_all(&download_root)
            .map_err(|_| AppError::internal("create_download_dir"))?;
        let engine_dir = data_dir.join("engine");
        std::fs::create_dir_all(&engine_dir)
            .map_err(|_| AppError::internal("create_engine_dir"))?;
        let config = engine_config_from_settings(&settings, &download_root, Some(&engine_dir));
        let engine = LibrqbitEngine::start(config)
            .await
            .map_err(|error| core_error(&CoreError::Engine(error)))?;
        let engine: Arc<dyn TorrentEngine> = Arc::new(engine);
        let clock = Arc::new(SystemClock::new());
        // `swarm-store` only ships the OS-keychain store on desktop targets.
        // Android has no SecretStore implementation until T7.1 adds Android
        // Keystore; pass `None` (fail closed) rather than a plaintext fallback
        // so keyed providers report `secret_unavailable`.
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        let secrets: Option<Arc<dyn SecretStore>> = Some(Arc::new(DesktopSecretStore::new()));
        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        let secrets: Option<Arc<dyn SecretStore>> = None;
        let backend = player
            .as_ref()
            .map(Player::backend)
            .or_else(|| windows_player.as_ref().map(WindowsPlayer::backend));
        match Core::start_with_services(
            engine.clone(),
            store,
            clock,
            CoreOptions::default(),
            secrets,
            backend,
        )
        .await
        {
            Ok((core, _report)) => {
                let core = Arc::new(core);
                let desktop = Arc::new(ShellDesktop::new(Arc::clone(&core), desktop_settings));
                desktop.start_workers();
                let update = UpdateController::start(updater, settings.update, settings.network);
                Ok(Self {
                    core,
                    data_dir,
                    player,
                    windows_player,
                    desktop,
                    update,
                    viewport: ViewportState::new(),
                })
            }
            Err(error) => {
                drop(engine.shutdown().await);
                Err(core_error(&error))
            }
        }
    }

    /// Builds state around an already started core (used by tests).
    #[must_use]
    pub fn from_core(core: Arc<Core>, data_dir: PathBuf) -> Self {
        let desktop = Arc::new(ShellDesktop::new(
            Arc::clone(&core),
            DesktopSettings::default(),
        ));
        desktop.start_workers();
        let update = UpdateController::start(
            Arc::new(UnsupportedBackend::default()),
            swarm_core::UpdateSettings::default(),
            swarm_core::NetworkSettings::default(),
        );
        Self {
            core,
            data_dir,
            player: None,
            windows_player: None,
            desktop,
            update,
            viewport: ViewportState::new(),
        }
    }

    /// Stops update work, the desktop workers, and the core actor.
    pub async fn shutdown(&self) {
        self.update.shutdown().await;
        self.desktop.shutdown().await;
        if self.core.shutdown().await.is_err() {
            warn!("core shutdown failed");
        }
    }

    /// Returns the running core handle.
    #[must_use]
    pub fn core(&self) -> &Arc<Core> {
        &self.core
    }

    /// Returns the shell-side desktop integration state.
    #[must_use]
    pub fn desktop(&self) -> &Arc<ShellDesktop> {
        &self.desktop
    }

    /// Returns the application update controller.
    #[must_use]
    pub fn update(&self) -> &Arc<UpdateController> {
        &self.update
    }

    /// Returns the shared torrent viewport state.
    #[must_use]
    pub fn viewport(&self) -> &ViewportState {
        &self.viewport
    }

    /// Returns the native player plugin handle when this platform injected one.
    #[must_use]
    pub fn player(&self) -> Option<&Arc<Player<tauri::Wry>>> {
        self.player.as_ref()
    }

    /// Returns the Windows libmpv player handle when the runtime DLL loaded.
    #[must_use]
    pub fn windows_player(&self) -> Option<&Arc<WindowsPlayer>> {
        self.windows_player.as_ref()
    }

    /// Returns the application data folder in use.
    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }
}

/// Resolves the default download folder (`Downloads` inside the user profile)
/// without extra dependencies; falls back to a temp folder when no profile
/// folder is discoverable.
#[must_use]
pub fn default_download_root() -> PathBuf {
    #[cfg(windows)]
    if let Some(profile) = std::env::var_os("USERPROFILE")
        && !profile.is_empty()
    {
        return PathBuf::from(profile).join("Downloads");
    }
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home).join("Downloads");
    }
    std::env::temp_dir().join("swarm-downloads")
}
