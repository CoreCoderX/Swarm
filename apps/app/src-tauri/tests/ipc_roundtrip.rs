//! End-to-end tests of the typed IPC contract on Tauri's mock runtime.
//!
//! The tests invoke the same handler the desktop app registers and intercept
//! channel messages before they reach a webview, so the command name, argument
//! names, error envelope, and event envelopes are verified on the wire shape
//! the generated TypeScript bindings target.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use swarm_app_lib::desktop::{
    AutostartController, DesktopError, DesktopSeams, Notifier, TrayController,
};
use swarm_app_lib::ipc;
use swarm_app_lib::state::AppState;
use swarm_app_lib::update::{
    AvailableUpdate, DownloadProgress, DownloadSummary, UpdateBackend, UpdateFuture, UpdateSupport,
};
use swarm_core::{NetworkSettings, UpdateChannel};
use swarm_ipc::desktop::{DesktopSettingsDto, ExternalSourceEvent, ShellLabelsDto};
use swarm_ipc::mobile::{MobileSettingsDto, MobileStatusDto};
use swarm_ipc::search::{SearchProviderInfoDto, SearchSettingsDto};
use swarm_ipc::torrent::{
    CoreSnapshotDto, CoreStreamEvent, GlobalStatsDto, SettingsDto, TorrentDto,
};
use swarm_ipc::update::{
    UpdateChannelDto, UpdatePhaseDto, UpdateSettingsDto, UpdateStatusDto, UpdateStreamEvent,
};
use swarm_ipc::{
    EventEnvelope, IPC_PROTOCOL_VERSION, PlaybackStreamEvent, SampleDelta, SampleResponse,
    SampleSnapshot, SampleStreamEvent, ThirdPartyNoticesDto,
};
use tauri::http::HeaderMap;
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri::{Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tempfile::TempDir;
use tokio::sync::watch;

type Captured = Arc<Mutex<Vec<(u32, usize, Value)>>>;

fn build_app() -> tauri::Result<(
    tauri::App<MockRuntime>,
    WebviewWindow<MockRuntime>,
    Captured,
)> {
    let captured: Captured = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&captured);
    let app = mock_builder()
        .invoke_handler(ipc::builder::<MockRuntime>().invoke_handler())
        .channel_interceptor(move |_webview, callback, index, body| {
            let InvokeResponseBody::Json(raw) = body else {
                return false;
            };
            let Ok(value) = serde_json::from_str::<Value>(raw) else {
                return false;
            };
            if let Ok(mut events) = sink.lock() {
                events.push((callback.0, index, value));
            }
            true
        })
        .build(mock_context(noop_assets()))?;
    let window = WebviewWindowBuilder::new(&app, "main", WebviewUrl::default()).build()?;
    Ok((app, window, captured))
}

#[allow(clippy::expect_used)]
fn build_stateful_app() -> (
    TempDir,
    tauri::App<MockRuntime>,
    WebviewWindow<MockRuntime>,
    Captured,
) {
    let dir = tempfile::tempdir().expect("temp data dir");
    let state = tauri::async_runtime::block_on(AppState::start(dir.path()))
        .expect("application state starts");
    let (app, window, captured) = build_mock_app_with_state(state);
    (dir, app, window, captured)
}

#[allow(clippy::expect_used)]
fn build_mock_app_with_state(
    state: AppState,
) -> (
    tauri::App<MockRuntime>,
    WebviewWindow<MockRuntime>,
    Captured,
) {
    let captured: Captured = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&captured);
    let app = mock_builder()
        .invoke_handler(ipc::builder::<MockRuntime>().invoke_handler())
        .manage(state)
        .channel_interceptor(move |_webview, callback, index, body| {
            let InvokeResponseBody::Json(raw) = body else {
                return false;
            };
            let Ok(value) = serde_json::from_str::<Value>(raw) else {
                return false;
            };
            if let Ok(mut events) = sink.lock() {
                events.push((callback.0, index, value));
            }
            true
        })
        .build(mock_context(noop_assets()))
        .expect("stateful mock app builds");
    let window = WebviewWindowBuilder::new(&app, "main", WebviewUrl::default())
        .build()
        .expect("window builds");
    (app, window, captured)
}

#[allow(clippy::expect_used)]
fn shutdown(app: &tauri::App<MockRuntime>) {
    let state = app.state::<AppState>();
    tauri::async_runtime::block_on(state.shutdown());
}

#[allow(clippy::expect_used)]
fn desktop(state: &AppState) -> Arc<swarm_app_lib::desktop::ShellDesktop> {
    tauri::async_runtime::block_on(state.desktop()).expect("desktop state ready")
}

#[allow(clippy::expect_used)]
fn core(state: &AppState) -> Arc<swarm_core::Core> {
    tauri::async_runtime::block_on(state.core()).expect("core state ready")
}

#[derive(Default)]
struct FakeAutostartState {
    enabled: bool,
    calls: Vec<&'static str>,
    fail_enable: Option<&'static str>,
    fail_is_enabled: Option<&'static str>,
}

#[derive(Default)]
struct FakeAutostart {
    state: Mutex<FakeAutostartState>,
}

impl FakeAutostart {
    fn with_enabled(enabled: bool) -> Self {
        Self {
            state: Mutex::new(FakeAutostartState {
                enabled,
                ..FakeAutostartState::default()
            }),
        }
    }

    #[allow(clippy::expect_used)]
    fn calls(&self) -> Vec<&'static str> {
        self.state.lock().expect("autostart lock").calls.clone()
    }

    #[allow(clippy::expect_used)]
    fn is_enabled(&self) -> bool {
        self.state.lock().expect("autostart lock").enabled
    }

    #[allow(clippy::expect_used)]
    fn fail_enable(&self, rule: &'static str) {
        self.state.lock().expect("autostart lock").fail_enable = Some(rule);
    }
}

impl AutostartController for FakeAutostart {
    #[allow(clippy::expect_used)]
    fn enable(&self) -> Result<(), DesktopError> {
        let mut state = self.state.lock().expect("autostart lock");
        state.calls.push("enable");
        if let Some(rule) = state.fail_enable {
            return Err(DesktopError::new(rule));
        }
        state.enabled = true;
        Ok(())
    }

    #[allow(clippy::expect_used)]
    fn disable(&self) -> Result<(), DesktopError> {
        let mut state = self.state.lock().expect("autostart lock");
        state.calls.push("disable");
        state.enabled = false;
        Ok(())
    }

    #[allow(clippy::expect_used)]
    fn is_enabled(&self) -> Result<bool, DesktopError> {
        let mut state = self.state.lock().expect("autostart lock");
        state.calls.push("is_enabled");
        if let Some(rule) = state.fail_is_enabled {
            return Err(DesktopError::new(rule));
        }
        Ok(state.enabled)
    }
}

#[derive(Default)]
struct FakeTray {
    applied: Mutex<Vec<ShellLabelsDto>>,
}

impl TrayController for FakeTray {
    #[allow(clippy::expect_used)]
    fn apply_labels(&self, labels: &ShellLabelsDto) -> Result<(), DesktopError> {
        self.applied.lock().expect("tray lock").push(labels.clone());
        Ok(())
    }
}

#[derive(Default)]
struct FakeNotifier {
    calls: Mutex<Vec<(String, String)>>,
}

impl Notifier for FakeNotifier {
    #[allow(clippy::expect_used)]
    fn notify(&self, title: &str, body: &str) -> Result<(), DesktopError> {
        self.calls
            .lock()
            .expect("notifier lock")
            .push((title.to_owned(), body.to_owned()));
        Ok(())
    }
}

#[allow(clippy::expect_used)]
fn wait_for_events(captured: &Captured, expected: usize) -> Vec<(u32, usize, Value)> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let events = captured.lock().expect("channel capture lock").clone();
        if events.len() >= expected {
            return events;
        }
        assert!(
            Instant::now() < deadline,
            "timed out after 5 s waiting for {expected} channel events; saw {}",
            events.len()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn desktop_settings_round_trip_and_autostart_reconciliation() {
    let (_dir, app, window, _captured) = build_stateful_app();
    let state = app.state::<AppState>();

    // Without OS seams, toggling start-on-login fails closed.
    let error = invoke(
        &window,
        "settings_set_desktop",
        json!({
            "desktop": { "startOnLogin": true, "hideToTrayOnClose": false }
        }),
    )
    .expect_err("autostart seam unavailable");
    assert_eq!(json_str(&error, "/code"), "desktop_autostart_failed");
    assert_eq!(
        json_str(&error, "/message_key"),
        "error.desktop.autostart_failed"
    );
    assert_eq!(json_str(&error, "/details/rule"), "unavailable");

    let defaults = invoke(&window, "settings_get", json!({})).expect("settings readable");
    let defaults: SettingsDto = serde_json::from_value(defaults).expect("typed settings");
    assert_eq!(
        defaults.desktop,
        DesktopSettingsDto {
            start_on_login: false,
            hide_to_tray_on_close: false,
        }
    );

    let autostart = Arc::new(FakeAutostart::with_enabled(false));
    let tray = Arc::new(FakeTray::default());
    let autostart_seam: Arc<dyn AutostartController> = autostart.clone();
    let tray_seam: Arc<dyn TrayController> = tray.clone();
    desktop(&state).install_seams(DesktopSeams {
        autostart: Some(autostart_seam),
        tray: Some(tray_seam),
        ..DesktopSeams::default()
    });

    let updated = invoke(
        &window,
        "settings_set_desktop",
        json!({
            "desktop": { "startOnLogin": true, "hideToTrayOnClose": true }
        }),
    )
    .expect("desktop settings saved");
    let updated: SettingsDto = serde_json::from_value(updated).expect("typed settings");
    assert_eq!(
        updated.desktop,
        DesktopSettingsDto {
            start_on_login: true,
            hide_to_tray_on_close: true,
        }
    );
    assert_eq!(autostart.calls(), vec!["is_enabled", "enable"]);
    assert!(autostart.is_enabled());

    // Changing only hide-to-tray leaves the OS login item untouched.
    let updated = invoke(
        &window,
        "settings_set_desktop",
        json!({
            "desktop": { "startOnLogin": true, "hideToTrayOnClose": false }
        }),
    )
    .expect("desktop settings saved");
    let updated: SettingsDto = serde_json::from_value(updated).expect("typed settings");
    assert!(!updated.desktop.hide_to_tray_on_close);
    assert_eq!(autostart.calls(), vec!["is_enabled", "enable"]);

    let reloaded = invoke(&window, "settings_get", json!({})).expect("settings reloaded");
    let reloaded: SettingsDto = serde_json::from_value(reloaded).expect("typed settings");
    assert_eq!(reloaded.desktop, updated.desktop);

    shutdown(&app);
}

#[test]
fn desktop_autostart_failure_is_typed_and_preserves_settings() {
    let (_dir, app, window, _captured) = build_stateful_app();
    let state = app.state::<AppState>();
    let autostart = Arc::new(FakeAutostart::with_enabled(false));
    autostart.fail_enable("os_error");
    let seam: Arc<dyn AutostartController> = autostart.clone();
    desktop(&state).install_seams(DesktopSeams {
        autostart: Some(seam),
        ..DesktopSeams::default()
    });

    let error = invoke(
        &window,
        "settings_set_desktop",
        json!({
            "desktop": { "startOnLogin": true, "hideToTrayOnClose": true }
        }),
    )
    .expect_err("autostart failure rejected");
    assert_eq!(json_str(&error, "/code"), "desktop_autostart_failed");
    assert_eq!(
        json_str(&error, "/message_key"),
        "error.desktop.autostart_failed"
    );
    assert_eq!(json_str(&error, "/details/rule"), "os_error");
    assert!(!autostart.is_enabled());

    let settings = invoke(&window, "settings_get", json!({})).expect("settings readable");
    let settings: SettingsDto = serde_json::from_value(settings).expect("typed settings");
    assert_eq!(
        settings.desktop,
        DesktopSettingsDto {
            start_on_login: false,
            hide_to_tray_on_close: false,
        }
    );

    shutdown(&app);
}

#[test]
fn desktop_autostart_rolls_back_when_core_persistence_fails() {
    let (_dir, app, window, _captured) = build_stateful_app();
    let state = app.state::<AppState>();
    let autostart = Arc::new(FakeAutostart::with_enabled(false));
    let seam: Arc<dyn AutostartController> = autostart.clone();
    desktop(&state).install_seams(DesktopSeams {
        autostart: Some(seam),
        ..DesktopSeams::default()
    });
    tauri::async_runtime::block_on(core(&state).shutdown()).expect("core shutdown");

    let error = invoke(
        &window,
        "settings_set_desktop",
        json!({
            "desktop": { "startOnLogin": true, "hideToTrayOnClose": false }
        }),
    )
    .expect_err("persistence failure rejected");
    assert_eq!(json_str(&error, "/code"), "internal");
    assert_eq!(json_str(&error, "/details/operation"), "core_unavailable");
    assert_eq!(
        autostart.calls(),
        vec!["is_enabled", "enable", "is_enabled", "disable"]
    );
    assert!(!autostart.is_enabled());

    shutdown(&app);
}

#[test]
fn desktop_labels_validate_apply_to_tray_and_gate_hide_on_close() {
    let (_dir, app, window, _captured) = build_stateful_app();
    let state = app.state::<AppState>();
    let tray = Arc::new(FakeTray::default());
    let notifier = Arc::new(FakeNotifier::default());
    let tray_seam: Arc<dyn TrayController> = tray.clone();
    let notifier_seam: Arc<dyn Notifier> = notifier;
    desktop(&state).install_seams(DesktopSeams {
        tray: Some(tray_seam),
        notifier: Some(notifier_seam),
        ..DesktopSeams::default()
    });

    let invalid = invoke(
        &window,
        "desktop_set_labels",
        json!({
            "labels": {
                "trayTooltip": "   ",
                "trayShow": "Show Swarm",
                "trayQuit": "Quit Swarm",
                "notificationTitle": "Download complete",
                "notificationBody": "{name} finished downloading."
            }
        }),
    )
    .expect_err("empty tooltip rejected");
    assert_eq!(json_str(&invalid, "/code"), "invalid_request");
    assert_eq!(json_str(&invalid, "/details/field"), "tray_tooltip");
    assert_eq!(json_str(&invalid, "/details/rule"), "empty");
    assert!(tray.applied.lock().expect("tray lock").is_empty());

    // Hide-to-tray needs a ready tray (labels applied), not just the setting.
    invoke(
        &window,
        "settings_set_desktop",
        json!({
            "desktop": { "startOnLogin": false, "hideToTrayOnClose": true }
        }),
    )
    .expect("desktop settings saved without touching autostart");
    assert!(!desktop(&state).should_hide_on_close());

    let labels = ShellLabelsDto {
        tray_tooltip: "Swarm".to_owned(),
        tray_show: "Show Swarm".to_owned(),
        tray_quit: "Quit Swarm".to_owned(),
        notification_title: "{name} complete".to_owned(),
        notification_body: "{name} finished downloading.".to_owned(),
    };
    let applied = invoke(&window, "desktop_set_labels", json!({ "labels": labels }))
        .expect("valid labels applied");
    assert_eq!(applied, Value::Null);
    let recorded = tray.applied.lock().expect("tray lock").clone();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded.first(), Some(&labels));
    assert!(desktop(&state).should_hide_on_close());

    desktop(&state).mark_quitting();
    assert!(!desktop(&state).should_hide_on_close());

    shutdown(&app);
}

#[test]
fn third_party_notices_include_version_and_generated_report() {
    let (_dir, app, window, _captured) = build_stateful_app();
    let value = invoke(&window, "third_party_notices", json!({})).expect("notices returned");
    let notices: ThirdPartyNoticesDto = serde_json::from_value(value).expect("typed notices");
    assert_eq!(notices.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(
        notices.text,
        include_str!("../../../../docs/licenses/THIRD-PARTY-NOTICES.txt")
    );
    assert!(notices.text.contains("GNU GENERAL PUBLIC LICENSE"));
    shutdown(&app);
}

#[test]
fn external_sources_snapshot_and_stream_magnets_and_torrent_files() {
    let (dir, app, window, captured) = build_stateful_app();
    let state = app.state::<AppState>();
    let first_hash = "ab".repeat(20);
    let canonical_magnet = |hash: &str| format!("magnet:?xt=urn%3Abtih%3A{hash}");
    let raw_magnet = |hash: &str| format!("magnet:?xt=urn:btih:{hash}");

    // Queued before the UI subscribes; unsupported schemes are ignored.
    desktop(&state).ingest_external_args_with_cwd(
        &[
            raw_magnet(&first_hash),
            "https://ignored.example/a.torrent".to_owned(),
        ],
        None,
    );
    let subscribed = invoke(
        &window,
        "external_sources_subscribe",
        json!({ "onEvent": "__CHANNEL__:61" }),
    )
    .expect("subscription starts");
    assert_eq!(subscribed, Value::Null);

    let events = wait_for_events(&captured, 1);
    let (callback_id, index, raw) = events.first().expect("snapshot captured");
    assert_eq!((*callback_id, *index), (61, 0));
    let snapshot: EventEnvelope<ExternalSourceEvent> =
        serde_json::from_value(raw.clone()).expect("snapshot envelope");
    assert_eq!(snapshot.protocol_version, IPC_PROTOCOL_VERSION);
    assert_eq!(snapshot.seq, 1);
    let ExternalSourceEvent::Snapshot { pending } = snapshot.payload else {
        panic!("first event must be a snapshot");
    };
    assert_eq!(pending.len(), 1);
    let source = pending.first().expect("pending magnet");
    assert_eq!(source.kind, "magnet");
    assert_eq!(source.text, canonical_magnet(&first_hash));
    assert_eq!(source.file_name, None);
    assert_eq!(source.file_bytes, None);

    // A magnet opened while the UI is subscribed is streamed immediately.
    let second_hash = "cd".repeat(20);
    desktop(&state).ingest_external_args_with_cwd(&[raw_magnet(&second_hash)], None);
    let events = wait_for_events(&captured, 2);
    let (callback_id, index, raw) = events.get(1).expect("magnet event captured");
    assert_eq!((*callback_id, *index), (61, 1));
    let update: EventEnvelope<ExternalSourceEvent> =
        serde_json::from_value(raw.clone()).expect("source envelope");
    assert_eq!(update.seq, 2);
    let ExternalSourceEvent::Source { source } = update.payload else {
        panic!("second event must be a source update");
    };
    assert_eq!(source.kind, "magnet");
    assert_eq!(source.text, canonical_magnet(&second_hash));

    // A `.torrent` path is read on a blocking worker and then streamed.
    let torrent_path = dir.path().join("opened.torrent");
    std::fs::write(&torrent_path, [0xde_u8, 0xad, 0xbe, 0xef]).expect("write torrent file");
    let torrent_arg = torrent_path.to_string_lossy().into_owned();
    desktop(&state).ingest_external_args_with_cwd(&[torrent_arg], None);
    let events = wait_for_events(&captured, 3);
    let (callback_id, index, raw) = events.get(2).expect("file event captured");
    assert_eq!((*callback_id, *index), (61, 2));
    let update: EventEnvelope<ExternalSourceEvent> =
        serde_json::from_value(raw.clone()).expect("file envelope");
    assert_eq!(update.seq, 3);
    let ExternalSourceEvent::Source { source } = update.payload else {
        panic!("third event must be a source update");
    };
    assert_eq!(source.kind, "file");
    assert_eq!(source.text, "");
    assert_eq!(source.file_name.as_deref(), Some("opened.torrent"));
    assert_eq!(
        source.file_bytes.as_deref(),
        Some(&[0xde_u8, 0xad, 0xbe, 0xef][..])
    );

    shutdown(&app);
}

#[allow(clippy::expect_used)]
fn json_str<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .expect("string field at JSON pointer")
}

fn invoke(window: &WebviewWindow<MockRuntime>, command: &str, body: Value) -> Result<Value, Value> {
    // Match the platform-local origin Tauri's ACL resolves for app commands,
    // as in `tauri::test`'s own `get_ipc_response` example. Unix uses the
    // custom `tauri://localhost` scheme; Windows and Android use http.
    let local_origin = if cfg!(any(windows, target_os = "android")) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    let url = local_origin
        .parse()
        .map_err(|_| Value::String("invalid invoke URL".to_owned()))?;
    let response = get_ipc_response(
        window,
        InvokeRequest {
            cmd: command.to_owned(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url,
            body: InvokeBody::Json(body),
            headers: HeaderMap::default(),
            invoke_key: INVOKE_KEY.to_owned(),
        },
    )?;
    response
        .deserialize::<Value>()
        .map_err(|error| Value::String(error.to_string()))
}

#[test]
fn sample_round_trip_streams_snapshot_then_delta() {
    let (_app, window, captured) = build_app().expect("mock app builds");
    let response = invoke(
        &window,
        "ipc_sample_roundtrip",
        json!({
            "request": { "label": "swarm", "increment": 7 },
            "onEvent": "__CHANNEL__:41"
        }),
    )
    .expect("valid request succeeds");
    let response: SampleResponse = serde_json::from_value(response).expect("typed response");
    assert_eq!(response.label, "swarm");
    assert_eq!(response.counter, 7);
    assert_eq!(response.snapshot_seq, 1);
    assert_eq!(response.delta_seq, 2);

    let captured = captured.lock().expect("channel capture lock");
    assert_eq!(captured.len(), 2);

    let (callback_id, first_index, first) = captured.first().expect("snapshot captured");
    assert_eq!((*callback_id, *first_index), (41, 0));
    let (callback_id, second_index, second) = captured.get(1).expect("delta captured");
    assert_eq!((*callback_id, *second_index), (41, 1));

    let snapshot: EventEnvelope<SampleStreamEvent> =
        serde_json::from_value(first.clone()).expect("snapshot envelope");
    let delta: EventEnvelope<SampleStreamEvent> =
        serde_json::from_value(second.clone()).expect("delta envelope");
    assert_eq!(snapshot.protocol_version, IPC_PROTOCOL_VERSION);
    assert_eq!(snapshot.seq, 1);
    assert!(snapshot.emitted_at_ms >= 1_700_000_000_000);
    assert_eq!(
        snapshot.payload,
        SampleStreamEvent::Snapshot {
            snapshot: SampleSnapshot {
                label: "swarm".to_owned(),
                counter: 0,
            },
        }
    );
    assert_eq!(delta.protocol_version, IPC_PROTOCOL_VERSION);
    assert_eq!(delta.seq, 2);
    assert_eq!(delta.emitted_at_ms, snapshot.emitted_at_ms);
    assert_eq!(
        delta.payload,
        SampleStreamEvent::Delta {
            delta: SampleDelta { counter_delta: 7 },
        }
    );
}

#[test]
fn invalid_request_returns_the_exact_error_envelope() {
    let (_app, window, captured) = build_app().expect("mock app builds");
    let error = invoke(
        &window,
        "ipc_sample_roundtrip",
        json!({
            "request": { "label": "swarm", "increment": 0 },
            "onEvent": "__CHANNEL__:7"
        }),
    )
    .expect_err("zero increment is rejected");
    assert_eq!(
        error,
        json!({
            "code": "invalid_request",
            "message_key": "error.ipc.invalid_request",
            "details": {
                "field": "increment",
                "rule": "out_of_range",
                "min": "1",
                "max": "1000"
            }
        })
    );
    assert!(captured.lock().expect("channel capture lock").is_empty());
}

#[test]
fn core_stream_snapshot_and_settings_round_trip_through_real_state() {
    let (_dir, app, window, captured) = build_stateful_app();

    let settings = invoke(&window, "settings_get", json!({})).expect("settings readable");
    let settings: SettingsDto = serde_json::from_value(settings).expect("typed settings");
    assert_eq!(settings.queue.max_active_downloads, 3);
    assert_eq!(settings.queue.max_active_seeds, 3);
    assert_eq!(settings.network.listen_port, None);
    assert_eq!(settings.paths.download_root, None);
    assert!(!settings.watch.enabled);
    assert_eq!(
        settings.search,
        SearchSettingsDto {
            torrents_csv_enabled: false,
            internet_archive_enabled: true,
            prowlarr_enabled: false,
            prowlarr_url: None,
            torznab_enabled: false,
            torznab_url: None,
        }
    );

    let labels = invoke(&window, "labels_list", json!({})).expect("labels list");
    assert_eq!(labels, json!([]));

    let stats = invoke(&window, "core_stats", json!({})).expect("stats readable");
    let stats: GlobalStatsDto = serde_json::from_value(stats).expect("typed stats");
    assert_eq!(stats.torrent_count, 0);
    assert_eq!(stats.history.len(), 0);

    let list = invoke(&window, "torrent_list", json!({})).expect("torrent list");
    assert_eq!(list, json!([]));

    let snapshot = invoke(
        &window,
        "core_subscribe",
        json!({ "onEvent": "__CHANNEL__:51" }),
    )
    .expect("core subscription starts");
    let snapshot: CoreSnapshotDto = serde_json::from_value(snapshot).expect("typed snapshot");
    assert_eq!(snapshot.torrents.len(), 0);

    let captured = captured.lock().expect("channel capture lock");
    let (callback_id, index, envelope) = captured.first().expect("snapshot captured");
    assert_eq!((*callback_id, *index), (51, 0));
    let envelope: EventEnvelope<CoreStreamEvent> =
        serde_json::from_value(envelope.clone()).expect("envelope shape");
    assert_eq!(envelope.protocol_version, IPC_PROTOCOL_VERSION);
    assert_eq!(envelope.seq, 1);
    assert!(matches!(
        envelope.payload,
        CoreStreamEvent::Snapshot { snapshot } if snapshot.torrents.is_empty()
    ));
    drop(captured);

    let updated = invoke(
        &window,
        "settings_set_queue",
        json!({ "limits": { "maxActiveDownloads": 2, "maxActiveSeeds": 4 } }),
    )
    .expect("queue settings saved");
    let updated: SettingsDto = serde_json::from_value(updated).expect("typed settings");
    assert_eq!(updated.queue.max_active_downloads, 2);
    assert_eq!(updated.queue.max_active_seeds, 4);

    shutdown(&app);
}

#[test]
fn core_set_viewport_validates_bounds_and_dedupes_in_order() {
    let (_dir, app, window, _captured) = build_stateful_app();
    let state = app.state::<AppState>();
    let mut viewport = state.viewport().subscribe();
    assert!(viewport.borrow_and_update().is_none());

    let too_many: Vec<String> = (0..257).map(|index| format!("{index:040x}")).collect();
    let error = invoke(
        &window,
        "core_set_viewport",
        json!({ "infoHashes": too_many }),
    )
    .expect_err("oversized viewport is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(
        json_str(&error, "/message_key"),
        "error.ipc.invalid_request"
    );
    assert_eq!(json_str(&error, "/details/field"), "info_hashes");
    assert_eq!(json_str(&error, "/details/rule"), "too_many");
    assert!(!viewport.has_changed().expect("open viewport channel"));

    let error = invoke(
        &window,
        "core_set_viewport",
        json!({ "infoHashes": ["not-a-hash"] }),
    )
    .expect_err("malformed info hash is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "info_hash");
    assert_eq!(json_str(&error, "/details/rule"), "invalid");
    assert!(!viewport.has_changed().expect("open viewport channel"));

    let first = "a".repeat(40);
    let second = "b".repeat(40);
    let accepted = invoke(
        &window,
        "core_set_viewport",
        json!({ "infoHashes": [first, second, first.to_uppercase()] }),
    )
    .expect("valid viewport accepted");
    assert_eq!(accepted, Value::Null);
    assert!(viewport.has_changed().expect("open viewport channel"));
    let reported = viewport.borrow_and_update().clone().expect("viewport set");
    let hexes: Vec<String> = reported.iter().map(|hash| hash.to_hex()).collect();
    assert_eq!(hexes, vec![first.clone(), second.clone()]);

    let empty = invoke(&window, "core_set_viewport", json!({ "infoHashes": [] }))
        .expect("empty viewport accepted");
    assert_eq!(empty, Value::Null);
    let reported = viewport.borrow_and_update().clone().expect("viewport set");
    assert!(
        reported.is_empty(),
        "empty viewport is Some(empty), not None"
    );

    shutdown(&app);
}

#[test]
#[allow(clippy::too_many_lines)]
fn invalid_inputs_and_missing_torrents_return_typed_error_envelopes() {
    let (_dir, app, window, _captured) = build_stateful_app();

    let error = invoke(&window, "torrent_get", json!({ "infoHash": "not-a-hash" }))
        .expect_err("malformed info hash is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(
        json_str(&error, "/message_key"),
        "error.ipc.invalid_request"
    );
    assert_eq!(json_str(&error, "/details/field"), "info_hash");
    assert_eq!(json_str(&error, "/details/rule"), "invalid");

    let error = invoke(
        &window,
        "torrent_remove",
        json!({ "infoHash": "a".repeat(40), "deleteFiles": false }),
    )
    .expect_err("missing torrent is reported");
    assert_eq!(json_str(&error, "/code"), "torrent_not_found");
    assert_eq!(
        json_str(&error, "/message_key"),
        "error.core.torrent_not_found"
    );
    assert_eq!(json_str(&error, "/details/info_hash"), "a".repeat(40));

    let error = invoke(
        &window,
        "settings_set_network",
        json!({
            "network": {
                "listenPort": 0,
                "listenMode": "tcpAndUtp",
                "enableDht": true,
                "enableTrackers": true,
                "enableLocalDiscovery": true,
                "enableUpnp": true,
                "proxyUrl": null,
                "bindDeviceName": null,
                "killSwitch": false
            }
        }),
    )
    .expect_err("zero listen port is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "listen_port");
    assert_eq!(json_str(&error, "/details/rule"), "zero");

    let error = invoke(
        &window,
        "settings_set_network",
        json!({
            "network": {
                "listenPort": null,
                "listenMode": "tcpAndUtp",
                "enableDht": true,
                "enableTrackers": true,
                "enableLocalDiscovery": true,
                "enableUpnp": true,
                "proxyUrl": null,
                "bindDeviceName": null,
                "killSwitch": true
            }
        }),
    )
    .expect_err("kill switch requires an interface");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "kill_switch");
    assert_eq!(json_str(&error, "/details/rule"), "interface_required");

    let error = invoke(
        &window,
        "torrent_add",
        json!({
            "request": {
                "sourceKind": "file",
                "source": "",
                "fileBytes": [],
                "fileSelection": null,
                "outputFolder": null,
                "trackers": [],
                "forceStart": false
            }
        }),
    )
    .expect_err("empty torrent file is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "file");
    assert_eq!(json_str(&error, "/details/rule"), "empty");

    let error = invoke(
        &window,
        "torrent_add",
        json!({
            "request": {
                "sourceKind": "magnet",
                "source": "not-a-magnet",
                "fileBytes": null,
                "fileSelection": null,
                "outputFolder": null,
                "trackers": [],
                "forceStart": false
            }
        }),
    )
    .expect_err("malformed magnet is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_magnet");
    assert_eq!(
        json_str(&error, "/message_key"),
        "error.domain.invalid_magnet"
    );

    // Failed commands must not have added anything.
    let list: Vec<TorrentDto> =
        serde_json::from_value(invoke(&window, "torrent_list", json!({})).expect("list"))
            .expect("typed list");
    assert_eq!(list.len(), 0);

    shutdown(&app);
}

#[test]
#[allow(clippy::too_many_lines)]
fn search_commands_validate_round_trip_and_never_echo_keys() {
    let (_dir, app, window, _captured) = build_stateful_app();

    let providers =
        invoke(&window, "search_providers", json!({})).expect("provider status readable");
    let providers: Vec<SearchProviderInfoDto> =
        serde_json::from_value(providers).expect("typed providers");
    let tokens: Vec<&str> = providers
        .iter()
        .map(|info| info.provider.as_str())
        .collect();
    assert_eq!(
        tokens,
        vec!["internet_archive", "torrents_csv", "prowlarr", "torznab"]
    );
    let ia = providers.first().expect("internet archive info");
    assert!(ia.enabled && ia.ready);
    assert!(!ia.key_configured);
    let tcsv = providers.get(1).expect("torrents csv info");
    assert!(!tcsv.enabled && !tcsv.ready);
    let prowlarr = providers.get(2).expect("prowlarr info");
    assert!(!prowlarr.enabled && !prowlarr.ready);
    assert!(!prowlarr.key_configured);
    let torznab = providers.get(3).expect("torznab info");
    assert!(!torznab.enabled && !torznab.ready);

    let long_query = "a".repeat(129);
    for (query, rule) in [("   ", "empty"), (long_query.as_str(), "too_long")] {
        let error = invoke(
            &window,
            "search",
            json!({ "request": { "query": query, "providers": [] } }),
        )
        .expect_err("invalid query rejected before any provider runs");
        assert_eq!(json_str(&error, "/code"), "search_invalid_query");
        assert_eq!(
            json_str(&error, "/message_key"),
            "error.search.invalid_query"
        );
        assert_eq!(json_str(&error, "/details/field"), "query");
        assert_eq!(json_str(&error, "/details/rule"), rule);
        assert!(!error.to_string().contains(query));
    }

    let error = invoke(
        &window,
        "search",
        json!({ "request": { "query": "linux", "providers": ["bittorrent"] } }),
    )
    .expect_err("unknown provider filter rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "providers");
    assert_eq!(json_str(&error, "/details/rule"), "invalid");

    let error = invoke(
        &window,
        "search_download",
        json!({ "provider": "internet_archive", "resultId": "missing-result" }),
    )
    .expect_err("stale result is rejected");
    assert_eq!(json_str(&error, "/code"), "search_download_failed");
    assert_eq!(
        json_str(&error, "/message_key"),
        "error.search.download_failed"
    );
    assert_eq!(json_str(&error, "/details/reason"), "result_not_found");

    let error = invoke(
        &window,
        "search_download",
        json!({ "provider": "not-a-provider", "resultId": "x" }),
    )
    .expect_err("unknown provider rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "provider");

    let cancelled =
        invoke(&window, "search_cancel", json!({})).expect("cancelling an idle search succeeds");
    assert_eq!(cancelled, Value::Null);

    // Invalid key values are rejected before the secret store is touched, and
    // the error envelope never echoes the attempted value.
    let sentinel = " sentinel-prowlarr-secret-value ";
    let error = invoke(
        &window,
        "search_set_prowlarr_key",
        json!({ "apiKey": sentinel }),
    )
    .expect_err("whitespace key rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "api_key");
    assert_eq!(json_str(&error, "/details/rule"), "invalid_character");
    assert!(!error.to_string().contains("sentinel-prowlarr-secret-value"));
    let error = invoke(
        &window,
        "search_set_torznab_key",
        json!({ "apiKey": "sentinel-torznab-secret\n" }),
    )
    .expect_err("control character key rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "api_key");
    assert_eq!(json_str(&error, "/details/rule"), "invalid_character");
    assert!(!error.to_string().contains("sentinel-torznab-secret"));
    let error = invoke(&window, "search_set_torznab_key", json!({ "apiKey": "" }))
        .expect_err("empty key rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/rule"), "empty");

    let error = invoke(
        &window,
        "settings_set_search",
        json!({
            "search": {
                "torrentsCsvEnabled": false,
                "internetArchiveEnabled": true,
                "prowlarrEnabled": true,
                "prowlarrUrl": "  ",
                "torznabEnabled": false,
                "torznabUrl": null
            }
        }),
    )
    .expect_err("enabling prowlarr requires a url");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "prowlarr_url");
    assert_eq!(json_str(&error, "/details/rule"), "required");

    let error = invoke(
        &window,
        "settings_set_search",
        json!({
            "search": {
                "torrentsCsvEnabled": false,
                "internetArchiveEnabled": true,
                "prowlarrEnabled": false,
                "prowlarrUrl": "ftp://prowlarr.example.test",
                "torznabEnabled": false,
                "torznabUrl": "https://torznab.example.test/api?apikey=sentinel-query-key"
            }
        }),
    )
    .expect_err("non-http url rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "prowlarr_url");
    assert_eq!(json_str(&error, "/details/rule"), "scheme");
    let error = invoke(
        &window,
        "settings_set_search",
        json!({
            "search": {
                "torrentsCsvEnabled": false,
                "internetArchiveEnabled": true,
                "prowlarrEnabled": false,
                "prowlarrUrl": null,
                "torznabEnabled": false,
                "torznabUrl": "https://torznab.example.test/api?apikey=sentinel-query-key"
            }
        }),
    )
    .expect_err("secret bearing url rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "torznab_url");
    assert_eq!(json_str(&error, "/details/rule"), "query_or_fragment");
    assert!(!error.to_string().contains("sentinel-query-key"));

    let updated = invoke(
        &window,
        "settings_set_search",
        json!({
            "search": {
                "torrentsCsvEnabled": true,
                "internetArchiveEnabled": true,
                "prowlarrEnabled": false,
                "prowlarrUrl": "  ",
                "torznabEnabled": false,
                "torznabUrl": null
            }
        }),
    )
    .expect("valid search settings saved");
    let updated: SettingsDto = serde_json::from_value(updated).expect("typed settings");
    assert!(updated.search.torrents_csv_enabled);
    assert!(updated.search.internet_archive_enabled);
    assert_eq!(updated.search.prowlarr_url, None);
    let settings = invoke(&window, "settings_get", json!({})).expect("settings reload");
    let settings: SettingsDto = serde_json::from_value(settings).expect("typed settings");
    assert_eq!(settings.search, updated.search);
    assert!(!settings.search.prowlarr_enabled);
    assert!(!settings.search.torznab_enabled);

    let providers =
        invoke(&window, "search_providers", json!({})).expect("provider status after enabling csv");
    let providers: Vec<SearchProviderInfoDto> =
        serde_json::from_value(providers).expect("typed providers");
    let tcsv = providers.get(1).expect("torrents csv info");
    assert!(tcsv.enabled && tcsv.ready);
    let serialized = serde_json::to_string(&providers).expect("serialize providers");
    assert!(!serialized.contains("\"key\""));
    assert!(!serialized.contains("\"secret\""));
    assert!(!serialized.contains("sentinel-"));

    let error = invoke(&window, "search_test_prowlarr", json!({}))
        .expect_err("prowlarr without url cannot be tested");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "prowlarr_url");
    let error = invoke(&window, "search_test_torznab", json!({}))
        .expect_err("torznab without url cannot be tested");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "torznab_url");

    shutdown(&app);
}

#[test]
fn playback_empty_session_round_trips_subscribe_state_report_and_close() {
    let (_dir, app, window, captured) = build_stateful_app();

    let state = invoke(&window, "playback_state", json!({})).expect("playback state readable");
    assert_eq!(state, Value::Null);

    let report = invoke(
        &window,
        "playback_report",
        json!({
            "report": {
                "infoHash": "a".repeat(40),
                "fileIndex": 0,
                "seekGeneration": 0,
                "status": "paused",
                "positionMs": 0,
                "durationMs": 0,
                "tracks": [],
                "error": null
            }
        }),
    )
    .expect("report for inactive session is ignored");
    assert_eq!(report, Value::Null);

    let closed =
        invoke(&window, "playback_close", json!({})).expect("closing without a session succeeds");
    assert_eq!(closed, Value::Null);

    let subscribed = invoke(
        &window,
        "playback_subscribe",
        json!({ "onEvent": "__CHANNEL__:61" }),
    )
    .expect("playback subscription starts");
    assert_eq!(subscribed, Value::Null);

    // Native surface reports are accepted and ignored when this shell injected
    // no Windows libmpv backend; malformed rectangles are rejected by the DTO.
    let hidden = invoke(&window, "playback_surface", json!({ "rect": null }))
        .expect("null surface rectangle is a no-op");
    assert_eq!(hidden, Value::Null);
    let shown = invoke(
        &window,
        "playback_surface",
        json!({ "rect": { "left": 12.5, "top": 40.0, "width": 640.0, "height": 360.0 } }),
    )
    .expect("surface rectangle is a no-op without a native player");
    assert_eq!(shown, Value::Null);
    // Command arguments are deserialized by Tauri before the body runs, so a
    // DTO `deny_unknown_fields` rejection arrives as a framework error (the UI
    // wrapper normalizes it to `ipc_unavailable`); assert the rejection only.
    assert!(
        invoke(
            &window,
            "playback_surface",
            json!({ "rect": { "left": 0.0, "top": 0.0, "width": 1.0, "height": 1.0, "extra": true } }),
        )
        .is_err(),
        "unknown rectangle fields are rejected"
    );

    let captured = captured.lock().expect("channel capture lock");
    let (callback_id, index, envelope) = captured.first().expect("snapshot captured");
    assert_eq!((*callback_id, *index), (61, 0));
    let envelope: EventEnvelope<PlaybackStreamEvent> =
        serde_json::from_value(envelope.clone()).expect("playback envelope shape");
    assert_eq!(envelope.protocol_version, IPC_PROTOCOL_VERSION);
    assert_eq!(envelope.seq, 1);
    assert_eq!(
        envelope.payload,
        PlaybackStreamEvent::Snapshot { snapshot: None }
    );
    drop(captured);

    shutdown(&app);
}

#[test]
#[allow(clippy::too_many_lines)]
fn playback_open_playlist_control_and_external_validate_inputs() {
    let (_dir, app, window, _captured) = build_stateful_app();
    let missing = "a".repeat(40);

    let error = invoke(
        &window,
        "playback_playlist",
        json!({ "infoHash": "not-a-hash" }),
    )
    .expect_err("malformed info hash is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "info_hash");
    assert_eq!(json_str(&error, "/details/rule"), "invalid");

    let error = invoke(&window, "playback_playlist", json!({ "infoHash": missing }))
        .expect_err("missing torrent playlist is rejected");
    assert_eq!(json_str(&error, "/code"), "torrent_not_found");
    assert_eq!(
        json_str(&error, "/message_key"),
        "error.core.torrent_not_found"
    );
    assert_eq!(json_str(&error, "/details/info_hash"), missing);

    let error = invoke(
        &window,
        "playback_open",
        json!({ "infoHash": "not-a-hash", "fileIndex": 0, "autoplay": true }),
    )
    .expect_err("malformed info hash is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "info_hash");

    let error = invoke(
        &window,
        "playback_open",
        json!({ "infoHash": missing, "fileIndex": 0, "autoplay": false }),
    )
    .expect_err("missing torrent cannot be opened");
    assert_eq!(json_str(&error, "/code"), "torrent_not_found");
    assert_eq!(json_str(&error, "/details/info_hash"), missing);

    let error = invoke(
        &window,
        "playback_control",
        json!({ "control": { "type": "play" } }),
    )
    .expect_err("controls require an active session");
    assert_eq!(json_str(&error, "/code"), "playback_not_active");
    assert_eq!(
        json_str(&error, "/message_key"),
        "error.playback.not_active"
    );
    assert_eq!(error.get("details"), Some(&json!({})));

    let error = invoke(
        &window,
        "playback_external",
        json!({ "infoHash": "not-a-hash", "fileIndex": 0, "source": "stream" }),
    )
    .expect_err("malformed info hash is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "info_hash");

    let error = invoke(
        &window,
        "playback_external",
        json!({ "infoHash": missing, "fileIndex": 0, "source": "https" }),
    )
    .expect_err("unknown external source is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "source");
    assert_eq!(json_str(&error, "/details/rule"), "invalid");

    // Core validation runs before the launcher, so a missing torrent never
    // spawns an external process.
    let error = invoke(
        &window,
        "playback_external",
        json!({ "infoHash": missing, "fileIndex": 0, "source": "stream" }),
    )
    .expect_err("missing torrent is rejected before launch");
    assert_eq!(json_str(&error, "/code"), "torrent_not_found");
    assert_eq!(json_str(&error, "/details/info_hash"), missing);

    shutdown(&app);
}

fn report_value(info_hash: &str, status: &str, tracks: &Value) -> Value {
    json!({
        "infoHash": info_hash,
        "fileIndex": 0,
        "seekGeneration": 0,
        "status": status,
        "positionMs": 0,
        "durationMs": 0,
        "tracks": tracks,
        "error": null
    })
}

#[test]
fn playback_report_validation_rejects_invalid_fields_before_core() {
    let (_dir, app, window, _captured) = build_stateful_app();
    let hash = "a".repeat(40);

    let error = invoke(
        &window,
        "playback_report",
        json!({
            "report": report_value(&hash, "stopped", &json!([]))
        }),
    )
    .expect_err("unknown status token is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(
        json_str(&error, "/message_key"),
        "error.ipc.invalid_request"
    );
    assert_eq!(json_str(&error, "/details/field"), "status");
    assert_eq!(json_str(&error, "/details/rule"), "invalid");

    let error = invoke(
        &window,
        "playback_report",
        json!({
            "report": report_value(
                &hash,
                "paused",
                &json!([{
                    "id": "t1",
                    "kind": "menu",
                    "label": "Menu",
                    "language": null,
                    "codec": null,
                    "selected": false,
                    "supported": true
                }])
            )
        }),
    )
    .expect_err("unknown track kind is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "tracks");
    assert_eq!(json_str(&error, "/details/rule"), "invalid");

    let error = invoke(
        &window,
        "playback_report",
        json!({
            "report": report_value("nope", "paused", &json!([]))
        }),
    )
    .expect_err("malformed info hash is rejected");
    assert_eq!(json_str(&error, "/code"), "invalid_request");
    assert_eq!(json_str(&error, "/details/field"), "info_hash");
    assert_eq!(json_str(&error, "/details/rule"), "invalid");

    shutdown(&app);
}

#[test]
fn update_settings_stream_and_fail_closed_commands_through_real_state() {
    let (_dir, app, window, captured) = build_stateful_app();

    let settings = invoke(&window, "settings_get", json!({})).expect("settings readable");
    let settings: SettingsDto = serde_json::from_value(settings).expect("typed settings");
    assert_eq!(
        settings.update,
        UpdateSettingsDto {
            enabled: false,
            channel: UpdateChannelDto::Stable,
        }
    );

    let status = invoke(&window, "update_status", json!({})).expect("status readable");
    let status: UpdateStatusDto = serde_json::from_value(status).expect("typed status");
    assert_eq!(status.phase, UpdatePhaseDto::Disabled);
    assert_eq!(status.current_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(status.available_version, None);
    assert_eq!(status.release_notes, None);
    assert_eq!(status.release_date, None);
    assert_eq!(status.downloaded_bytes, 0);
    assert_eq!(status.total_bytes, None);
    assert_eq!(status.error, None);

    for (command, body) in [
        ("update_check", json!({})),
        ("update_download_and_install", json!({})),
        ("update_cancel", json!({})),
    ] {
        let error = invoke(&window, command, body).expect_err("disabled command rejected");
        assert_eq!(json_str(&error, "/code"), "update_disabled");
        assert_eq!(json_str(&error, "/message_key"), "error.update.disabled");
    }

    let subscribed = invoke(
        &window,
        "update_subscribe",
        json!({ "onEvent": "__CHANNEL__:71" }),
    )
    .expect("update subscription starts");
    let subscribed: UpdateStatusDto =
        serde_json::from_value(subscribed).expect("typed subscription status");
    assert_eq!(subscribed.phase, UpdatePhaseDto::Disabled);

    let events = wait_for_events(&captured, 1);
    let (callback_id, index, raw) = events.first().expect("snapshot captured");
    assert_eq!((*callback_id, *index), (71, 0));
    let snapshot: EventEnvelope<UpdateStreamEvent> =
        serde_json::from_value(raw.clone()).expect("update snapshot envelope");
    assert_eq!(snapshot.protocol_version, IPC_PROTOCOL_VERSION);
    assert_eq!(snapshot.seq, 1);
    let UpdateStreamEvent::Snapshot { status } = snapshot.payload else {
        panic!("first update event must be a snapshot");
    };
    assert_eq!(status.phase, UpdatePhaseDto::Disabled);

    // Enabling on the default (unsupported) backend fails closed and streams
    // a transition to Unsupported; the setting persists for the next launch.
    let updated = invoke(
        &window,
        "settings_set_update",
        json!({ "update": { "enabled": true, "channel": "beta" } }),
    )
    .expect("update settings saved");
    let updated: SettingsDto = serde_json::from_value(updated).expect("typed settings");
    assert_eq!(
        updated.update,
        UpdateSettingsDto {
            enabled: true,
            channel: UpdateChannelDto::Beta,
        }
    );
    let events = wait_for_events(&captured, 2);
    let (callback_id, index, raw) = events.get(1).expect("status update captured");
    assert_eq!((*callback_id, *index), (71, 1));
    let transition: EventEnvelope<UpdateStreamEvent> =
        serde_json::from_value(raw.clone()).expect("update status envelope");
    assert_eq!(transition.seq, 2);
    let UpdateStreamEvent::Status { status } = transition.payload else {
        panic!("second update event must be a status update");
    };
    assert_eq!(status.phase, UpdatePhaseDto::Unsupported);

    let reloaded = invoke(&window, "settings_get", json!({})).expect("settings reloaded");
    let reloaded: SettingsDto = serde_json::from_value(reloaded).expect("typed settings");
    assert_eq!(reloaded.update, updated.update);

    let error = invoke(&window, "update_check", json!({})).expect_err("unsupported check rejected");
    assert_eq!(json_str(&error, "/code"), "update_unsupported");
    assert_eq!(json_str(&error, "/message_key"), "error.update.unsupported");
    assert_eq!(json_str(&error, "/details/rule"), "unsupported");

    let disabled = invoke(
        &window,
        "settings_set_update",
        json!({ "update": { "enabled": false, "channel": "beta" } }),
    )
    .expect("update settings disabled");
    let disabled: SettingsDto = serde_json::from_value(disabled).expect("typed settings");
    assert!(!disabled.update.enabled);
    let events = wait_for_events(&captured, 3);
    let (_, _, raw) = events.get(2).expect("disabled status captured");
    let transition: EventEnvelope<UpdateStreamEvent> =
        serde_json::from_value(raw.clone()).expect("update status envelope");
    assert_eq!(transition.seq, 3);
    let UpdateStreamEvent::Status { status } = transition.payload else {
        panic!("third update event must be a status update");
    };
    assert_eq!(status.phase, UpdatePhaseDto::Disabled);

    shutdown(&app);
}

#[test]
fn mobile_settings_status_and_permission_commands_fail_closed_on_desktop() {
    let (_dir, app, window, _captured) = build_stateful_app();

    let settings: SettingsDto =
        serde_json::from_value(invoke(&window, "settings_get", json!({})).expect("settings"))
            .expect("typed settings");
    assert_eq!(settings.mobile, MobileSettingsDto::default());

    let status: MobileStatusDto =
        serde_json::from_value(invoke(&window, "mobile_status", json!({})).expect("status"))
            .expect("typed mobile status");
    assert_eq!(status, MobileStatusDto::unsupported());

    let insets: swarm_ipc::mobile::SafeAreaInsetsDto = serde_json::from_value(
        invoke(&window, "mobile_safe_area_insets", json!({})).expect("insets"),
    )
    .expect("typed safe-area insets");
    assert_eq!(insets, swarm_ipc::mobile::SafeAreaInsetsDto::default());

    let dynamic_color: swarm_ipc::mobile::DynamicColorDto = serde_json::from_value(
        invoke(&window, "mobile_dynamic_color", json!({})).expect("dynamic color"),
    )
    .expect("typed dynamic color");
    assert_eq!(dynamic_color, swarm_ipc::mobile::DynamicColorDto::default());
    assert!(!dynamic_color.available);

    let error = invoke(
        &window,
        "mobile_request_permission",
        json!({ "permission": "notifications" }),
    )
    .expect_err("permission request is Android-only");
    assert_eq!(json_str(&error, "/code"), "mobile_unsupported");
    assert_eq!(json_str(&error, "/message_key"), "error.mobile.unsupported");
    assert_eq!(json_str(&error, "/details/rule"), "not_android");

    let updated: SettingsDto = serde_json::from_value(
        invoke(
            &window,
            "settings_set_mobile",
            json!({ "mobile": { "wifiOnly": true, "batteryAware": true } }),
        )
        .expect("mobile settings saved"),
    )
    .expect("typed settings");
    assert_eq!(
        updated.mobile,
        MobileSettingsDto {
            wifi_only: true,
            battery_aware: true,
        }
    );

    let reloaded: SettingsDto =
        serde_json::from_value(invoke(&window, "settings_get", json!({})).expect("reloaded"))
            .expect("typed settings");
    assert_eq!(reloaded.mobile, updated.mobile);

    shutdown(&app);
}

#[test]
fn ready_updater_check_subscribe_and_install_round_trip() {
    let dir = tempfile::tempdir().expect("temp data dir");
    let backend = Arc::new(FakeUpdater::default());
    let updater: Arc<dyn UpdateBackend> = backend.clone();
    let state = tauri::async_runtime::block_on(AppState::start_with_updater(dir.path(), updater))
        .expect("application state starts");
    let (app, window, captured) = build_mock_app_with_state(state);

    let enabled = invoke(
        &window,
        "settings_set_update",
        json!({ "update": { "enabled": true, "channel": "beta" } }),
    )
    .expect("update settings saved");
    let enabled: SettingsDto = serde_json::from_value(enabled).expect("typed settings");
    assert!(enabled.update.enabled);

    let subscribed = invoke(
        &window,
        "update_subscribe",
        json!({ "onEvent": "__CHANNEL__:72" }),
    )
    .expect("update subscription starts");
    let subscribed: UpdateStatusDto =
        serde_json::from_value(subscribed).expect("typed subscription status");
    assert_eq!(subscribed.phase, UpdatePhaseDto::Idle);
    assert_eq!(subscribed.current_version, "1.0.0");

    let events = wait_for_events(&captured, 1);
    let (callback_id, index, raw) = events.first().expect("snapshot captured");
    assert_eq!((*callback_id, *index), (72, 0));
    let snapshot: EventEnvelope<UpdateStreamEvent> =
        serde_json::from_value(raw.clone()).expect("update snapshot envelope");
    assert_eq!(snapshot.seq, 1);
    assert!(matches!(
        snapshot.payload,
        UpdateStreamEvent::Snapshot { status } if status.phase == UpdatePhaseDto::Idle
    ));

    let checking = invoke(&window, "update_check", json!({})).expect("update check starts");
    let checking: UpdateStatusDto =
        serde_json::from_value(checking).expect("typed checking status");
    assert_eq!(checking.phase, UpdatePhaseDto::Checking);

    let available = wait_for_update_phase(&captured, UpdatePhaseDto::Available);
    assert_eq!(available.available_version.as_deref(), Some("2.0.0"));
    assert_eq!(available.release_notes.as_deref(), Some("Line 1\nLine 2"));
    assert_eq!(
        available.release_date.as_deref(),
        Some("2026-12-31T12:00:00Z")
    );
    assert_eq!(backend.channels(), vec![UpdateChannel::Beta]);

    let downloading =
        invoke(&window, "update_download_and_install", json!({})).expect("download starts");
    let downloading: UpdateStatusDto =
        serde_json::from_value(downloading).expect("typed downloading status");
    assert_eq!(downloading.phase, UpdatePhaseDto::Downloading);
    assert_eq!(downloading.available_version.as_deref(), Some("2.0.0"));

    let installing = wait_for_update_phase(&captured, UpdatePhaseDto::Installing);
    assert_eq!(installing.phase, UpdatePhaseDto::Installing);
    assert_eq!(installing.available_version.as_deref(), Some("2.0.0"));
    assert_eq!(installing.downloaded_bytes, 100);
    assert_eq!(installing.total_bytes, Some(100));

    let events = captured.lock().expect("channel capture lock").clone();
    let ready_seen = events.iter().any(|(_, _, raw)| {
        let Ok(envelope) = serde_json::from_value::<EventEnvelope<UpdateStreamEvent>>(raw.clone())
        else {
            return false;
        };
        matches!(
            envelope.payload,
            UpdateStreamEvent::Status { status }
                if status.phase == UpdatePhaseDto::Ready
                    && status.downloaded_bytes == 100
                    && status.total_bytes == Some(100)
        )
    });
    assert!(ready_seen, "Ready transition streamed before install");

    let error =
        invoke(&window, "update_cancel", json!({})).expect_err("install is not cancellable");
    assert_eq!(json_str(&error, "/code"), "update_not_ready");
    assert_eq!(json_str(&error, "/message_key"), "error.update.not_ready");

    shutdown(&app);
}

#[derive(Default)]
struct FakeUpdater {
    channels: Mutex<Vec<UpdateChannel>>,
}

impl FakeUpdater {
    fn channels(&self) -> Vec<UpdateChannel> {
        self.channels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl UpdateBackend for FakeUpdater {
    fn support(&self) -> UpdateSupport {
        UpdateSupport::Ready
    }

    fn current_version(&self) -> String {
        "1.0.0".to_owned()
    }

    fn check<'a>(
        &'a self,
        channel: UpdateChannel,
        _network: &'a NetworkSettings,
        _cancel: watch::Receiver<bool>,
    ) -> UpdateFuture<'a, Option<AvailableUpdate>> {
        self.channels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(channel);
        Box::pin(async {
            Ok(Some(AvailableUpdate {
                version: "2.0.0".to_owned(),
                release_notes: Some("Line 1\r\nLine 2".to_owned()),
                release_date: Some("2026-12-31T12:00:00Z".to_owned()),
            }))
        })
    }

    fn download(
        &self,
        progress: DownloadProgress,
        _cancel: watch::Receiver<bool>,
    ) -> UpdateFuture<'_, DownloadSummary> {
        Box::pin(async move {
            progress.report(40, Some(100));
            progress.report(100, Some(100));
            Ok(DownloadSummary {
                downloaded_bytes: 100,
                total_bytes: Some(100),
            })
        })
    }

    fn install(&self) -> UpdateFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn clear(&self) {}
}

#[allow(clippy::expect_used)]
fn wait_for_update_phase(captured: &Captured, expected: UpdatePhaseDto) -> UpdateStatusDto {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let events = captured.lock().expect("channel capture lock").clone();
        let last = events.iter().rev().find_map(|(_, _, raw)| {
            let envelope =
                serde_json::from_value::<EventEnvelope<UpdateStreamEvent>>(raw.clone()).ok()?;
            match envelope.payload {
                UpdateStreamEvent::Snapshot { status } | UpdateStreamEvent::Status { status } => {
                    Some(status)
                }
            }
        });
        if let Some(status) = &last
            && status.phase == expected
        {
            return status.clone();
        }
        assert!(
            Instant::now() < deadline,
            "timed out after 5 s waiting for update phase {expected:?}; last status: {last:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
