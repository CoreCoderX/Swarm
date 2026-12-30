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
use swarm_ipc::search::{SearchProviderInfoDto, SearchSettingsDto};
use swarm_ipc::torrent::{
    CoreSnapshotDto, CoreStreamEvent, GlobalStatsDto, SettingsDto, TorrentDto,
};
use swarm_ipc::{
    EventEnvelope, IPC_PROTOCOL_VERSION, PlaybackStreamEvent, SampleDelta, SampleResponse,
    SampleSnapshot, SampleStreamEvent,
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
