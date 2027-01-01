//! Desktop-only OS seams and Tauri plugin wiring.
//!
//! Everything in this module is compiled only on Windows, macOS, and Linux
//! (`AGENTS.md` A2.2). Tauri and third-party plugin types stay behind this
//! boundary; [`super`] works against the seam traits so its logic stays
//! testable without a webview.

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};

use swarm_core::ProgramAction;
use swarm_ipc::desktop::{AppPlatformDto, ShellLabelsDto, current_platform};
use tauri::menu::{IsMenuItem, Menu, MenuEvent, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_notification::NotificationExt;
use tracing::warn;

use super::{
    ActionRunner, AutostartController, DesktopError, DesktopSeams, Notifier, TrayController,
};
use crate::state::AppState;

/// Label of the main application window from `tauri.conf.json`.
const MAIN_WINDOW_LABEL: &str = "main";
/// Stable identifier of the single tray icon.
const TRAY_ID: &str = "swarm-tray";
/// Menu item id that restores the main window.
const MENU_SHOW_ID: &str = "tray-show";
/// Menu item id that exits the application.
const MENU_QUIT_ID: &str = "tray-quit";
/// Name of the short-lived thread that reaps spawned completion-action
/// processes so they do not stay zombies.
const ACTION_REAPER_THREAD: &str = "swarm-action-reaper";

/// Login-item controller backed by `tauri-plugin-autostart`.
pub(crate) struct TauriAutostart {
    app: AppHandle<Wry>,
}

impl TauriAutostart {
    fn new(app: AppHandle<Wry>) -> Self {
        Self { app }
    }

    fn manager(
        &self,
    ) -> Result<tauri::State<'_, tauri_plugin_autostart::AutoLaunchManager>, DesktopError> {
        self.app
            .try_state::<tauri_plugin_autostart::AutoLaunchManager>()
            .ok_or_else(|| DesktopError::new("unavailable"))
    }
}

impl AutostartController for TauriAutostart {
    fn enable(&self) -> Result<(), DesktopError> {
        if current_platform() == AppPlatformDto::Flatpak {
            return Err(DesktopError::new("flatpak"));
        }
        self.manager()?
            .enable()
            .map_err(|_| DesktopError::new("os_error"))
    }

    fn disable(&self) -> Result<(), DesktopError> {
        if current_platform() == AppPlatformDto::Flatpak {
            return Err(DesktopError::new("flatpak"));
        }
        self.manager()?
            .disable()
            .map_err(|_| DesktopError::new("os_error"))
    }

    fn is_enabled(&self) -> Result<bool, DesktopError> {
        // Flatpak's sandbox cannot register a host login item, so report the
        // registration as absent without touching the plugin and let callers
        // treat the feature as unavailable.
        if current_platform() == AppPlatformDto::Flatpak {
            return Ok(false);
        }
        self.manager()?
            .is_enabled()
            .map_err(|_| DesktopError::new("os_error"))
    }
}

/// Notification controller backed by `tauri-plugin-notification`.
pub(crate) struct TauriNotifier {
    app: AppHandle<Wry>,
}

impl TauriNotifier {
    fn new(app: AppHandle<Wry>) -> Self {
        Self { app }
    }
}

impl Notifier for TauriNotifier {
    fn notify(&self, title: &str, body: &str) -> Result<(), DesktopError> {
        // `NotificationExt::notification` panics when the plugin state is
        // missing, so check for it first.
        if self
            .app
            .try_state::<tauri_plugin_notification::Notification<Wry>>()
            .is_none()
        {
            return Err(DesktopError::new("unavailable"));
        }
        self.app
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show()
            .map_err(|_| DesktopError::new("os_error"))
    }
}

struct TrayHandles {
    tray: TrayIcon<Wry>,
    show: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

/// Tray icon and menu controller backed by Tauri's tray API.
///
/// The tray is built lazily on the first [`TrayController::apply_labels`] call
/// because it needs the localized labels. Tauri's tray and menu methods block
/// until the main thread executes them, so they must never run on the main
/// thread; [`super::ShellDesktop::set_labels`] calls this seam from a blocking
/// worker. The handle mutex is therefore only ever locked off the main thread,
/// and the main-thread menu/tray event handlers never touch it.
pub(crate) struct TauriTray {
    app: AppHandle<Wry>,
    handles: Mutex<Option<TrayHandles>>,
}

impl TauriTray {
    fn new(app: AppHandle<Wry>) -> Self {
        Self {
            app,
            handles: Mutex::new(None),
        }
    }

    fn build(&self, labels: &ShellLabelsDto) -> Result<TrayHandles, DesktopError> {
        let show = MenuItem::with_id(
            &self.app,
            MENU_SHOW_ID,
            &labels.tray_show,
            true,
            Option::<&str>::None,
        )
        .map_err(|_| DesktopError::new("os_error"))?;
        let quit = MenuItem::with_id(
            &self.app,
            MENU_QUIT_ID,
            &labels.tray_quit,
            true,
            Option::<&str>::None,
        )
        .map_err(|_| DesktopError::new("os_error"))?;
        let menu = Menu::with_items(
            &self.app,
            &[&show as &dyn IsMenuItem<Wry>, &quit as &dyn IsMenuItem<Wry>],
        )
        .map_err(|_| DesktopError::new("os_error"))?;
        let mut builder = TrayIconBuilder::<Wry>::with_id(TRAY_ID)
            .menu(&menu)
            .tooltip(&labels.tray_tooltip)
            .show_menu_on_left_click(false)
            .on_menu_event(|app, event| handle_menu_event(app, &event))
            .on_tray_icon_event(|tray, event| handle_tray_event(tray, &event));
        if let Some(icon) = self.app.default_window_icon().cloned() {
            builder = builder.icon(icon);
        }
        let tray = builder
            .build(&self.app)
            .map_err(|_| DesktopError::new("os_error"))?;
        Ok(TrayHandles { tray, show, quit })
    }
}

impl TrayController for TauriTray {
    fn apply_labels(&self, labels: &ShellLabelsDto) -> Result<(), DesktopError> {
        let mut guard = self.handles.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(handles) = guard.as_ref() {
            handles
                .show
                .set_text(&labels.tray_show)
                .map_err(|_| DesktopError::new("os_error"))?;
            handles
                .quit
                .set_text(&labels.tray_quit)
                .map_err(|_| DesktopError::new("os_error"))?;
            handles
                .tray
                .set_tooltip(Some(&labels.tray_tooltip))
                .map_err(|_| DesktopError::new("os_error"))?;
            return Ok(());
        }
        let handles = self.build(labels)?;
        *guard = Some(handles);
        Ok(())
    }
}

/// Completion action runner backed by OS commands.
pub(crate) struct TauriActionRunner;

impl ActionRunner for TauriActionRunner {
    fn open_folder(&self, folder: &Path) -> Result<(), DesktopError> {
        spawn_detached(open_folder_command(folder))
    }

    fn run_program(&self, action: &ProgramAction) -> Result<(), DesktopError> {
        let mut command = Command::new(&action.program);
        command.args(&action.args);
        spawn_detached(command)
    }
}

fn open_folder_command(folder: &Path) -> Command {
    #[cfg(target_os = "windows")]
    let mut command = Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(target_os = "linux")]
    let mut command = Command::new("xdg-open");
    command.arg(folder);
    command
}

fn spawn_detached(mut command: Command) -> Result<(), DesktopError> {
    let mut child = command
        .spawn()
        .map_err(|_| DesktopError::new("spawn_failed"))?;
    let reaper = std::thread::Builder::new()
        .name(ACTION_REAPER_THREAD.to_owned())
        .spawn(move || {
            if child.wait().is_err() {
                warn!(
                    rule = "wait_failed",
                    "completion action process wait failed"
                );
            }
        });
    if reaper.is_err() {
        warn!(
            rule = "reaper_failed",
            "completion action reaper thread failed to start"
        );
    }
    Ok(())
}

/// Shows, restores, and focuses the main application window.
pub(crate) fn show_main_window(app: &AppHandle<Wry>) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        warn!(rule = "window_missing", "main window not found");
        return;
    };
    if window.show().is_err() {
        warn!(rule = "show_failed", "main window show failed");
    }
    if window.is_minimized().unwrap_or(false) && window.unminimize().is_err() {
        warn!(rule = "unminimize_failed", "main window unminimize failed");
    }
    if window.set_focus().is_err() {
        warn!(rule = "focus_failed", "main window focus failed");
    }
}

fn handle_menu_event(app: &AppHandle<Wry>, event: &MenuEvent) {
    match event.id().as_ref() {
        MENU_SHOW_ID => show_main_window(app),
        MENU_QUIT_ID => {
            if let Some(state) = app.try_state::<AppState>()
                && let Some(inner) = state.ready_inner()
            {
                inner.desktop().mark_quitting();
            }
            app.exit(0);
        }
        _ => {}
    }
}

fn handle_tray_event(tray: &TrayIcon<Wry>, event: &TrayIconEvent) {
    match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
        | TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => show_main_window(tray.app_handle()),
        _ => {}
    }
}

/// Intercepts main-window close requests when the user enabled hiding to the
/// tray and the tray icon actually exists.
pub(crate) fn on_window_event(window: &tauri::Window<Wry>, event: &tauri::WindowEvent) {
    if window.label() != MAIN_WINDOW_LABEL {
        return;
    }
    let tauri::WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    let Some(state) = window.app_handle().try_state::<AppState>() else {
        return;
    };
    let Some(inner) = state.ready_inner() else {
        return;
    };
    if inner.desktop().should_hide_on_close() {
        api.prevent_close();
        if window.hide().is_err() {
            warn!(rule = "hide_failed", "main window hide failed");
        }
    }
}

/// Subscribes to OS deep-link deliveries and registers startup URLs where the
/// platform requires it.
///
/// The deep-link plugin already emits a startup event during its own setup,
/// before our listener exists, and stores that URL in `get_current`. On
/// Windows and Linux the same `magnet:` argument is also ingested from the
/// process arguments, so `get_current` is only read on macOS to avoid
/// ingesting a startup link twice.
pub(crate) fn register_deep_links(app: &AppHandle<Wry>) {
    let handle = app.clone();
    app.deep_link().on_open_url(move |event| {
        show_main_window(&handle);
        if let Some(state) = handle.try_state::<AppState>()
            && let Some(inner) = state.ready_inner()
        {
            let urls = event.urls();
            inner.desktop().ingest_external_urls(&urls);
        }
    });
    #[cfg(target_os = "macos")]
    match app.deep_link().get_current() {
        Ok(Some(urls)) => {
            if let Some(state) = app.try_state::<AppState>()
                && let Some(inner) = state.ready_inner()
            {
                inner.desktop().ingest_external_urls(&urls);
            }
        }
        Ok(None) => {}
        Err(_) => warn!(
            rule = "deep_link_current_failed",
            "deep link startup URLs unavailable"
        ),
    }
    #[cfg(target_os = "linux")]
    if app.deep_link().register_all().is_err() {
        warn!(
            rule = "deep_link_register_failed",
            "deep link scheme registration failed"
        );
    }
}

/// Builds the desktop OS seams installed on [`super::ShellDesktop`].
pub(crate) fn os_seams(app: &AppHandle<Wry>) -> DesktopSeams {
    DesktopSeams {
        autostart: Some(Arc::new(TauriAutostart::new(app.clone()))),
        notifier: Some(Arc::new(TauriNotifier::new(app.clone()))),
        tray: Some(Arc::new(TauriTray::new(app.clone()))),
        actions: Some(Arc::new(TauriActionRunner)),
    }
}

/// Single-instance plugin; must be registered first so a second launch exits
/// before any other plugin initializes.
pub(crate) fn single_instance_plugin() -> tauri::plugin::TauriPlugin<Wry> {
    tauri_plugin_single_instance::init(|app, args, cwd| {
        show_main_window(app);
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        let Some(inner) = state.ready_inner() else {
            return;
        };
        let forwarded = args.get(1..).unwrap_or(&[]);
        inner
            .desktop()
            .ingest_external_args_with_cwd(forwarded, Some(Path::new(&cwd)));
    })
}

/// Autostart plugin configured with the default app name and no extra args.
pub(crate) fn autostart_plugin() -> tauri::plugin::TauriPlugin<Wry> {
    tauri_plugin_autostart::Builder::new().build::<Wry>()
}

/// Notification plugin.
pub(crate) fn notification_plugin() -> tauri::plugin::TauriPlugin<Wry> {
    tauri_plugin_notification::init::<Wry>()
}

/// Window-state plugin; never persists visibility so the window is not
/// restored hidden when the app was closed to the tray.
pub(crate) fn window_state_plugin() -> tauri::plugin::TauriPlugin<Wry> {
    use tauri_plugin_window_state::StateFlags;

    tauri_plugin_window_state::Builder::new()
        .with_state_flags(
            StateFlags::SIZE
                | StateFlags::POSITION
                | StateFlags::MAXIMIZED
                | StateFlags::DECORATIONS
                | StateFlags::FULLSCREEN,
        )
        .build::<Wry>()
}

/// Deep-link plugin; its config type is private, so it is erased behind the
/// `Plugin` trait.
pub(crate) fn deep_link_plugin() -> impl tauri::plugin::Plugin<Wry> + 'static {
    tauri_plugin_deep_link::init::<Wry>()
}
