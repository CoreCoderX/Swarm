//! End-to-end tests of the typed IPC contract on Tauri's mock runtime.
//!
//! The tests invoke the same handler the desktop app registers and intercept
//! channel messages before they reach a webview, so the command name, argument
//! names, error envelope, and event envelopes are verified on the wire shape
//! the generated TypeScript bindings target.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use swarm_app_lib::ipc;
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
use tauri::{WebviewUrl, WebviewWindow, WebviewWindowBuilder};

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
