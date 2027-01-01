//! Process-wide application state: the running core actor and its data folder.
//!
//! The Tauri shell owns no business logic; it opens the SQLite store and the
//! embedded engine under the app data folder (or `SWARM_DATA_DIR` when set for
//! isolated verification), builds the engine configuration from persisted
//! settings, and starts the core actor.
//!
//! Android cannot resolve application paths or call its native platform plugin
//! inside Tauri's setup callback: every platform command is dispatched to the
//! Android main thread, which is still inside setup until it returns. Android
//! therefore manages a pending [`AppState`] and publishes the ready inner state
//! from a background task once the main event loop is running.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use swarm_core::{
    Core, CoreError, CoreOptions, MobileConditions, SystemClock, engine_config_from_settings,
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
use crate::mobile::MobileController;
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

/// Ready application services, published once startup finishes.
pub(crate) struct AppInner {
    core: Arc<Core>,
    player: Option<Arc<Player<tauri::Wry>>>,
    windows_player: Option<Arc<WindowsPlayer>>,
    desktop: Arc<ShellDesktop>,
    update: Arc<UpdateController>,
    mobile: Option<Arc<MobileController>>,
}

impl AppInner {
    pub(crate) fn core(&self) -> Arc<Core> {
        Arc::clone(&self.core)
    }

    pub(crate) fn desktop(&self) -> Arc<ShellDesktop> {
        Arc::clone(&self.desktop)
    }

    pub(crate) fn update(&self) -> Arc<UpdateController> {
        Arc::clone(&self.update)
    }

    pub(crate) fn mobile(&self) -> Option<Arc<MobileController>> {
        self.mobile.clone()
    }
}

#[derive(Clone)]
// Pending/Failed are produced only by the Android deferred bootstrap; desktop
// startup should fail `build_app` before the state is managed.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
enum ReadyState {
    Pending,
    Ready(Arc<AppInner>),
    Failed(AppError),
}

/// Shared state managed by Tauri and cloned into commands.
pub struct AppState {
    ready: watch::Sender<ReadyState>,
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
        let downloads_default = default_download_root();
        // `swarm-store` only ships the OS-keychain store on desktop targets.
        // Android injects the Keystore-backed store from the deferred bootstrap.
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        let secrets: Option<Arc<dyn SecretStore>> = Some(Arc::new(DesktopSecretStore::new()));
        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        let secrets: Option<Arc<dyn SecretStore>> = None;
        let inner = start_core(
            data_dir,
            &downloads_default,
            "engine",
            player,
            windows_player,
            updater,
            secrets,
            MobileConditions::unrestricted(),
        )
        .await?;
        Ok(Self::ready(inner))
    }

    fn ready(inner: AppInner) -> Self {
        let (ready, _receiver) = watch::channel(ReadyState::Ready(Arc::new(inner)));
        Self {
            ready,
            viewport: ViewportState::new(),
        }
    }

    /// Creates a pending state whose services are published by the Android
    /// deferred bootstrap.
    #[cfg(target_os = "android")]
    pub(crate) fn pending() -> Self {
        let (ready, _receiver) = watch::channel(ReadyState::Pending);
        Self {
            ready,
            viewport: ViewportState::new(),
        }
    }

    /// Starts the Android core and mobile controller off the main thread and
    /// publishes the ready state when bootstrap finishes.
    #[cfg(target_os = "android")]
    pub(crate) fn start_deferred_android(
        &self,
        platform: tauri_plugin_platform_android::Platform<tauri::Wry>,
        player: Arc<Player<tauri::Wry>>,
    ) {
        let ready = self.ready.clone();
        crate::spawn_task(async move {
            match bootstrap_android(platform.clone(), player).await {
                Ok(inner) => {
                    ready.send_replace(ReadyState::Ready(Arc::new(inner)));
                }
                Err(error) => {
                    let message = format!(
                        "Swarm startup failed: code={} message_key={} details={:?}",
                        error.code, error.message_key, error.details
                    );
                    if platform.log_error(&message).await.is_err() {
                        warn!(
                            operation = "android_startup",
                            rule = "log_failed",
                            "Android startup error could not be written to logcat"
                        );
                    }
                    tracing::error!(
                        operation = "android_startup",
                        code = %error.code,
                        "application startup failed"
                    );
                    ready.send_replace(ReadyState::Failed(error));
                }
            }
        });
    }

    /// Waits until startup finishes and returns the shared ready services.
    pub(crate) async fn inner(&self) -> Result<Arc<AppInner>, AppError> {
        let mut receiver = self.ready.subscribe();
        loop {
            let state = receiver.borrow_and_update().clone();
            match state {
                ReadyState::Ready(inner) => return Ok(inner),
                ReadyState::Failed(error) => return Err(error),
                ReadyState::Pending => {}
            }
            if receiver.changed().await.is_err() {
                return Err(AppError::internal("startup_unavailable"));
            }
        }
    }

    /// Returns the ready services when startup has finished, without waiting.
    pub(crate) fn ready_inner(&self) -> Option<Arc<AppInner>> {
        match &*self.ready.borrow() {
            ReadyState::Ready(inner) => Some(Arc::clone(inner)),
            ReadyState::Pending | ReadyState::Failed(_) => None,
        }
    }

    /// Stops update work, the desktop workers, the mobile controller, and the
    /// core actor.
    pub async fn shutdown(&self) {
        let Some(inner) = self.ready_inner() else {
            return;
        };
        inner.update.shutdown().await;
        inner.desktop.shutdown().await;
        if let Some(mobile) = &inner.mobile {
            mobile.shutdown().await;
        }
        if inner.core.shutdown().await.is_err() {
            warn!("core shutdown failed");
        }
    }

    /// Returns the running core handle.
    ///
    /// # Errors
    ///
    /// Returns the startup failure envelope when startup failed.
    pub async fn core(&self) -> Result<Arc<Core>, AppError> {
        Ok(self.inner().await?.core())
    }

    /// Returns the shell-side desktop integration state.
    ///
    /// # Errors
    ///
    /// Returns the startup failure envelope when startup failed.
    pub async fn desktop(&self) -> Result<Arc<ShellDesktop>, AppError> {
        Ok(self.inner().await?.desktop())
    }

    /// Returns the application update controller.
    ///
    /// # Errors
    ///
    /// Returns the startup failure envelope when startup failed.
    pub async fn update(&self) -> Result<Arc<UpdateController>, AppError> {
        Ok(self.inner().await?.update())
    }

    /// Returns the Android mobile controller when this build has one.
    ///
    /// # Errors
    ///
    /// Returns the startup failure envelope when startup failed.
    pub async fn mobile(&self) -> Result<Option<Arc<MobileController>>, AppError> {
        Ok(self.inner().await?.mobile())
    }

    /// Returns the shared torrent viewport state.
    #[must_use]
    pub fn viewport(&self) -> &ViewportState {
        &self.viewport
    }

    /// Returns the native player plugin handle when this platform injected one.
    ///
    /// # Errors
    ///
    /// Returns the startup failure envelope when startup failed.
    pub async fn player(&self) -> Result<Option<Arc<Player<tauri::Wry>>>, AppError> {
        Ok(self.inner().await?.player.clone())
    }

    /// Returns the Windows libmpv player handle when the runtime DLL loaded.
    #[must_use]
    pub fn windows_player(&self) -> Option<Arc<WindowsPlayer>> {
        self.ready_inner()?.windows_player.clone()
    }
}

#[cfg(target_os = "android")]
async fn bootstrap_android(
    platform: tauri_plugin_platform_android::Platform<tauri::Wry>,
    player: Arc<Player<tauri::Wry>>,
) -> Result<AppInner, AppError> {
    use crate::mobile::{MobileCore, MobileExternalSink, MobilePlatform, platform_error_rule};
    use tauri_plugin_platform_android::AndroidSecretStore;

    let storage = platform.storage_info().await.map_err(|error| {
        AppError::internal("android_storage").with_detail("rule", platform_error_rule(&error))
    })?;
    let root = storage.app_storage_root().ok_or_else(|| {
        AppError::internal("android_storage").with_detail("rule", "no_storage_root")
    })?;
    let workspace = root.join("swarm");
    let downloads = workspace.join("downloads");
    let secrets: Arc<dyn SecretStore> = Arc::new(AndroidSecretStore::new(platform.clone()));
    let inner = start_core(
        &workspace,
        &downloads,
        "session",
        Some(player),
        None,
        Arc::new(UnsupportedBackend::default()),
        Some(secrets),
        MobileConditions::default(),
    )
    .await?;
    let platform_seam: Arc<dyn MobilePlatform> = Arc::new(platform);
    let core_seam: Arc<dyn MobileCore> = inner.core.clone();
    // Android share-sheet and `magnet:` intents join the same validated
    // external-source queue the UI already consumes on desktop.
    let external_sink: Arc<dyn MobileExternalSink> = inner.desktop.clone();
    let mobile = Arc::new(MobileController::start(
        platform_seam,
        core_seam,
        external_sink,
    ));
    Ok(AppInner {
        mobile: Some(mobile),
        ..inner
    })
}

#[allow(clippy::too_many_arguments)]
async fn start_core(
    data_dir: &Path,
    default_download_root_path: &Path,
    engine_dir_name: &str,
    player: Option<Arc<Player<tauri::Wry>>>,
    windows_player: Option<Arc<WindowsPlayer>>,
    updater: Arc<dyn UpdateBackend>,
    secrets: Option<Arc<dyn SecretStore>>,
    conditions_on_start: MobileConditions,
) -> Result<AppInner, AppError> {
    let data_dir = data_dir.to_path_buf();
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
        .unwrap_or_else(|| default_download_root_path.to_path_buf());
    std::fs::create_dir_all(&download_root)
        .map_err(|_| AppError::internal("create_download_dir"))?;
    let engine_dir = data_dir.join(engine_dir_name);
    std::fs::create_dir_all(&engine_dir).map_err(|_| AppError::internal("create_engine_dir"))?;
    let config = engine_config_from_settings(&settings, &download_root, Some(&engine_dir));
    let engine = LibrqbitEngine::start(config)
        .await
        .map_err(|error| core_error(&CoreError::Engine(error)))?;
    let engine: Arc<dyn TorrentEngine> = Arc::new(engine);
    let clock = Arc::new(SystemClock::new());
    let backend = player
        .as_ref()
        .map(Player::backend)
        .or_else(|| windows_player.as_ref().map(WindowsPlayer::backend));
    let core = match Core::start_with_services(
        engine.clone(),
        store,
        clock,
        CoreOptions::default(),
        secrets,
        backend,
    )
    .await
    {
        Ok((core, _report)) => Arc::new(core),
        Err(error) => {
            drop(engine.shutdown().await);
            return Err(core_error(&error));
        }
    };
    if let Err(error) = core.set_transfer_conditions(conditions_on_start).await {
        if core.shutdown().await.is_err() {
            warn!("core shutdown failed after transfer condition failure");
        }
        return Err(core_error(&error));
    }
    let desktop = Arc::new(ShellDesktop::new(Arc::clone(&core), desktop_settings));
    desktop.start_workers();
    let update = UpdateController::start(updater, settings.update, settings.network);
    Ok(AppInner {
        core,
        player,
        windows_player,
        desktop,
        update,
        mobile: None,
    })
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
