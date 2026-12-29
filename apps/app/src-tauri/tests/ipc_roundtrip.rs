//! End-to-end tests of the typed IPC contract on Tauri's mock runtime.
//!
//! The tests invoke the same handler the desktop app registers and intercept
//! channel messages before they reach a webview, so the command name, argument
//! names, error envelope, and event envelopes are verified on the wire shape
//! the generated TypeScript bindings target.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use swarm_app_lib::ipc;
use swarm_app_lib::state::AppState;
use swarm_ipc::torrent::{
    CoreSnapshotDto, CoreStreamEvent, GlobalStatsDto, SettingsDto, TorrentDto,
};
use swarm_ipc::{
    EventEnvelope, IPC_PROTOCOL_VERSION, SampleDelta, SampleResponse, SampleSnapshot,
    SampleStreamEvent,
};
use tauri::http::HeaderMap;
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri::{Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tempfile::TempDir;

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
    (dir, app, window, captured)
}

#[allow(clippy::expect_used)]
fn shutdown(app: &tauri::App<MockRuntime>) {
    let state = app.state::<AppState>();
    tauri::async_runtime::block_on(state.core().shutdown()).expect("core shuts down");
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
