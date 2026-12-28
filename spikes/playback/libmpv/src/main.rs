//! Throwaway T0.4 spike: drive libmpv through its C client API on Windows.
//!
//! Links against `libmpv-2.dll` with MSVC `raw-dylib` (no import library), loads
//! one HTTP URL (optionally with an external subtitle URL), plays until the
//! clock advances or the file ends, prints one JSON line with the observed
//! tracks and position, and exits.

use std::env;
use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::process::ExitCode;
use std::time::{Duration, Instant};

const MPV_FORMAT_NONE: c_int = 0;
const MPV_FORMAT_STRING: c_int = 1;
const MPV_FORMAT_FLAG: c_int = 3;
const MPV_FORMAT_INT64: c_int = 4;
const MPV_FORMAT_DOUBLE: c_int = 5;
const MPV_FORMAT_NODE: c_int = 6;
const MPV_FORMAT_NODE_ARRAY: c_int = 7;
const MPV_FORMAT_NODE_MAP: c_int = 8;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_END_FILE_REASON_EOF: c_int = 0;

#[repr(C)]
struct MpvNode {
    u: MpvNodeUnion,
    format: c_int,
}

#[repr(C)]
union MpvNodeUnion {
    string: *mut c_char,
    flag: c_int,
    int64: i64,
    double_: c_double,
    list: *mut MpvNodeList,
}

#[repr(C)]
struct MpvNodeList {
    num: c_int,
    values: *mut MpvNode,
    keys: *mut *mut c_char,
}

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
}

#[link(name = "libmpv-2", kind = "raw-dylib")]
unsafe extern "C" {
    fn mpv_create() -> *mut c_void;
    fn mpv_initialize(ctx: *mut c_void) -> c_int;
    fn mpv_set_option_string(ctx: *mut c_void, name: *const c_char, data: *const c_char) -> c_int;
    fn mpv_get_property(
        ctx: *mut c_void,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int;
    fn mpv_command(ctx: *mut c_void, args: *mut *const c_char) -> c_int;
    fn mpv_wait_event(ctx: *mut c_void, timeout: c_double) -> *mut MpvEvent;
    fn mpv_free(data: *mut c_void);
    fn mpv_free_node_contents(node: *mut MpvNode);
    fn mpv_terminate_destroy(ctx: *mut c_void);
    fn mpv_error_string(error: c_int) -> *const c_char;
    fn mpv_client_api_version() -> u64;
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(url) = args.first() else {
        return Err("usage: libmpv-probe <url> [external-subtitle-url]".to_string());
    };
    let sub = args.get(1).map(String::as_str);

    // SAFETY: every pointer passed to libmpv comes from a live allocation or a
    // checked non-null return; the context is destroyed on every exit path.
    unsafe {
        let ctx = mpv_create();
        if ctx.is_null() {
            return Err("mpv_create returned null".to_string());
        }
        for (name, value) in [
            ("config", "no"),
            ("terminal", "no"),
            ("vo", "null"),
            ("ao", "null"),
            ("hwdec", "no"),
            ("audio-display", "no"),
            ("load-scripts", "no"),
            ("ytdl", "no"),
            ("input-default-bindings", "no"),
            ("osc", "no"),
            ("osd-level", "0"),
        ] {
            set_option(ctx, name, value);
        }
        let init = mpv_initialize(ctx);
        if init < 0 {
            mpv_terminate_destroy(ctx);
            return Err(format!("mpv_initialize failed: {}", error_string(init)));
        }

        let api_version = mpv_client_api_version();
        let mpv_version = get_string(ctx, "mpv-version").unwrap_or_default();
        let started = Instant::now();
        let mut loaded = false;
        let mut end_reason: Option<c_int> = None;
        let mut end_error: Option<c_int> = None;
        let mut sub_added = false;
        let mut last_position = 0.0_f64;
        let mut reached_playing = false;

        let load = command(ctx, &["loadfile", url, "replace"]);
        if load < 0 {
            mpv_terminate_destroy(ctx);
            return Err(format!("loadfile failed: {}", error_string(load)));
        }

        while started.elapsed() < Duration::from_secs(10) {
            let event = mpv_wait_event(ctx, 0.1);
            if event.is_null() {
                break;
            }
            let event = &*event;
            if event.event_id == MPV_EVENT_FILE_LOADED {
                loaded = true;
                if let Some(sub_url) = sub
                    && !sub_added
                {
                    command(ctx, &["sub-add", sub_url, "select"]);
                    sub_added = true;
                }
            } else if event.event_id == MPV_EVENT_END_FILE {
                if !event.data.is_null() {
                    // SAFETY: MPV_EVENT_END_FILE carries mpv_event_end_file.
                    let end = &*(event.data as *const MpvEventEndFile);
                    end_reason = Some(end.reason);
                    end_error = Some(end.error);
                }
                break;
            }
            if loaded {
                if let Some(position) = get_double(ctx, "time-pos") {
                    last_position = position;
                }
                if last_position >= 0.5 {
                    reached_playing = true;
                    break;
                }
            }
        }

        // Let a freshly added external subtitle finish loading before reading
        // the track list; mpv_events caused by it are drained and ignored.
        if sub_added {
            let deadline = Instant::now() + Duration::from_millis(700);
            while Instant::now() < deadline {
                let _ = mpv_wait_event(ctx, 0.1);
            }
        }

        let duration = get_double(ctx, "duration");
        let final_position = get_double(ctx, "time-pos").unwrap_or(last_position);
        let tracks = track_list_json(ctx);
        let ended_eof = end_reason == Some(MPV_END_FILE_REASON_EOF);
        let error_code = end_error.unwrap_or(0);
        let played = loaded && error_code == 0 && (reached_playing || ended_eof);

        let mut json = String::from("{");
        json.push_str(&format!("\"url\":\"{}\"", json_escape(url)));
        json.push_str(&format!(
            ",\"mpvVersion\":\"{}\"",
            json_escape(&mpv_version)
        ));
        json.push_str(&format!(
            ",\"clientApiVersion\":\"{}.{}\"",
            api_version >> 16,
            api_version & 0xffff
        ));
        json.push_str(&format!(",\"loaded\":{loaded}"));
        json.push_str(&format!(",\"played\":{played}"));
        json.push_str(&format!(",\"timePos\":{final_position:.3}"));
        match duration {
            Some(value) => json.push_str(&format!(",\"duration\":{value:.3}")),
            None => json.push_str(",\"duration\":null"),
        }
        match end_reason {
            Some(reason) => json.push_str(&format!(",\"endReason\":{reason}")),
            None => json.push_str(",\"endReason\":null"),
        }
        if error_code != 0 {
            json.push_str(&format!(
                ",\"error\":\"{}\"",
                json_escape(&error_string(error_code))
            ));
        } else {
            json.push_str(",\"error\":null");
        }
        json.push_str(",\"tracks\":[");
        json.push_str(&tracks.join(","));
        json.push(']');
        json.push('}');
        println!("{json}");

        command(ctx, &["quit"]);
        mpv_terminate_destroy(ctx);
    }
    Ok(())
}

unsafe fn set_option(ctx: *mut c_void, name: &str, value: &str) {
    let (Ok(name), Ok(value)) = (CString::new(name), CString::new(value)) else {
        return;
    };
    // SAFETY: pointers are valid for the duration of the call.
    let _ = unsafe { mpv_set_option_string(ctx, name.as_ptr(), value.as_ptr()) };
}

unsafe fn error_string(code: c_int) -> String {
    // SAFETY: mpv_error_string returns a static string for any code.
    let ptr = unsafe { mpv_error_string(code) };
    // SAFETY: mpv_error_string returns a static NUL-terminated string.
    unsafe { c_string(ptr) }
}

unsafe fn c_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: caller guarantees a NUL-terminated string.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

unsafe fn command(ctx: *mut c_void, args: &[&str]) -> c_int {
    let strings: Vec<CString> = args
        .iter()
        .filter_map(|arg| CString::new(*arg).ok())
        .collect();
    let mut pointers: Vec<*const c_char> = strings.iter().map(|arg| arg.as_ptr()).collect();
    pointers.push(std::ptr::null());
    // SAFETY: the array is NUL-terminated and alive across the call.
    unsafe { mpv_command(ctx, pointers.as_mut_ptr()) }
}

unsafe fn get_double(ctx: *mut c_void, name: &str) -> Option<f64> {
    let Ok(name) = CString::new(name) else {
        return None;
    };
    let mut value: c_double = 0.0;
    // SAFETY: value is a valid out-pointer for MPV_FORMAT_DOUBLE.
    let rc = unsafe {
        mpv_get_property(
            ctx,
            name.as_ptr(),
            MPV_FORMAT_DOUBLE,
            (&raw mut value).cast::<c_void>(),
        )
    };
    (rc >= 0).then_some(value)
}

unsafe fn get_string(ctx: *mut c_void, name: &str) -> Option<String> {
    let Ok(name) = CString::new(name) else {
        return None;
    };
    let mut value: *mut c_char = std::ptr::null_mut();
    // SAFETY: value is a valid out-pointer for MPV_FORMAT_STRING; the returned
    // string is released with mpv_free.
    let rc = unsafe {
        mpv_get_property(
            ctx,
            name.as_ptr(),
            MPV_FORMAT_STRING,
            (&raw mut value).cast::<c_void>(),
        )
    };
    if rc < 0 || value.is_null() {
        return None;
    }
    // SAFETY: mpv allocated a NUL-terminated string.
    let text = unsafe { c_string(value) };
    // SAFETY: mpv_get_property MPV_FORMAT_STRING memory is freed with mpv_free.
    unsafe { mpv_free(value.cast::<c_void>()) };
    Some(text)
}

unsafe fn map_get<'a>(node: &'a MpvNode, key: &str) -> Option<&'a MpvNode> {
    if node.format != MPV_FORMAT_NODE_MAP {
        return None;
    }
    // SAFETY: format guarantees u.list is a valid mpv_node_list.
    let list = unsafe { node.u.list.as_ref()? };
    let count = usize::try_from(list.num).ok()?;
    if count == 0 || list.values.is_null() || list.keys.is_null() {
        return None;
    }
    // SAFETY: count entries are valid per mpv_node_list contract.
    let keys = unsafe { std::slice::from_raw_parts(list.keys, count) };
    let values = unsafe { std::slice::from_raw_parts(list.values, count) };
    for (index, key_ptr) in keys.iter().enumerate() {
        // SAFETY: keys are NUL-terminated strings owned by the list.
        if unsafe { c_string(*key_ptr) } == key {
            return values.get(index);
        }
    }
    None
}

fn node_text(node: &MpvNode) -> String {
    match node.format {
        // SAFETY: format determines the active union field.
        MPV_FORMAT_STRING => unsafe { c_string(node.u.string) },
        MPV_FORMAT_FLAG => match unsafe { node.u.flag } {
            0 => "false".to_string(),
            _ => "true".to_string(),
        },
        MPV_FORMAT_INT64 => unsafe { node.u.int64 }.to_string(),
        MPV_FORMAT_DOUBLE => unsafe { node.u.double_ }.to_string(),
        _ => String::new(),
    }
}

fn node_bool(node: &MpvNode) -> bool {
    matches!(node.format, MPV_FORMAT_FLAG) && unsafe { node.u.flag } != 0
}

unsafe fn track_list_json(ctx: *mut c_void) -> Vec<String> {
    let Ok(name) = CString::new("track-list") else {
        return Vec::new();
    };
    let mut node = MpvNode {
        u: MpvNodeUnion { int64: 0 },
        format: MPV_FORMAT_NONE,
    };
    // SAFETY: node is a valid out-pointer for MPV_FORMAT_NODE.
    let rc = unsafe {
        mpv_get_property(
            ctx,
            name.as_ptr(),
            MPV_FORMAT_NODE,
            (&raw mut node).cast::<c_void>(),
        )
    };
    if rc < 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    if node.format == MPV_FORMAT_NODE_ARRAY {
        // SAFETY: format guarantees u.list is valid.
        if let Some(list) = unsafe { node.u.list.as_ref() }
            && let Ok(count) = usize::try_from(list.num)
            && count > 0
            && !list.values.is_null()
        {
            // SAFETY: count entries are valid per mpv_node_list contract.
            let items = unsafe { std::slice::from_raw_parts(list.values, count) };
            for item in items {
                // SAFETY: map_get reads only within node-owned memory.
                let id = unsafe { map_get(item, "id") }
                    .map(node_text)
                    .unwrap_or_default();
                let kind = unsafe { map_get(item, "type") }
                    .map(node_text)
                    .unwrap_or_default();
                let codec = unsafe { map_get(item, "codec") }
                    .map(node_text)
                    .unwrap_or_default();
                let lang = unsafe { map_get(item, "lang") }
                    .map(node_text)
                    .unwrap_or_default();
                let title = unsafe { map_get(item, "title") }
                    .map(node_text)
                    .unwrap_or_default();
                let selected = unsafe { map_get(item, "selected") }.is_some_and(node_bool);
                let external = unsafe { map_get(item, "external") }.is_some_and(node_bool);
                out.push(format!(
                    "{{\"id\":\"{}\",\"type\":\"{}\",\"codec\":\"{}\",\"lang\":\"{}\",\"title\":\"{}\",\"selected\":{},\"external\":{}}}",
                    json_escape(&id),
                    json_escape(&kind),
                    json_escape(&codec),
                    json_escape(&lang),
                    json_escape(&title),
                    selected,
                    external
                ));
            }
        }
    }
    // SAFETY: frees the node contents returned by mpv_get_property.
    unsafe { mpv_free_node_contents(&raw mut node) };
    out
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}
