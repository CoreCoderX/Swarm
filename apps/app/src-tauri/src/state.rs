//! Process-wide application state: the running core actor and its data folder.
//!
//! The Tauri shell owns no business logic; it opens the SQLite store and the
//! embedded engine under the app data folder (or `SWARM_DATA_DIR` when set for
//! isolated verification), builds the engine configuration from persisted
//! settings, and starts the core actor.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use swarm_core::{Core, CoreError, CoreOptions, SystemClock, engine_config_from_settings};
use swarm_domain::AppError;
use swarm_engine::{LibrqbitEngine, TorrentEngine};
use swarm_ipc::torrent::core_error;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
use swarm_store::DesktopSecretStore;
use swarm_store::{SecretStore, SqliteStore, Store};
use tauri_plugin_player_android::Player;
use tauri_plugin_player_windows::WindowsPlayer;

/// Shared state managed by Tauri and cloned into commands.
pub struct AppState {
    core: Arc<Core>,
    data_dir: PathBuf,
    player: Option<Arc<Player<tauri::Wry>>>,
    windows_player: Option<Arc<WindowsPlayer>>,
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
        Self::start_inner(data_dir.as_ref(), None, None).await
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
        Self::start_inner(data_dir.as_ref(), player, None).await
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
    ) -> Result<Self, AppError> {
        Self::start_inner(data_dir.as_ref(), None, windows_player).await
    }

    async fn start_inner(
        data_dir: &Path,
        player: Option<Arc<Player<tauri::Wry>>>,
        windows_player: Option<Arc<WindowsPlayer>>,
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
            Ok((core, _report)) => Ok(Self {
                core: Arc::new(core),
                data_dir,
                player,
                windows_player,
            }),
            Err(error) => {
                drop(engine.shutdown().await);
                Err(core_error(&error))
            }
        }
    }

    /// Builds state around an already started core (used by tests).
    #[must_use]
    pub fn from_core(core: Arc<Core>, data_dir: PathBuf) -> Self {
        Self {
            core,
            data_dir,
            player: None,
            windows_player: None,
        }
    }

    /// Returns the running core handle.
    #[must_use]
    pub fn core(&self) -> &Arc<Core> {
        &self.core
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
