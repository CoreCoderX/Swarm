//! Runtime loader for `libmpv-2.dll` and typed wrappers over its C client API.
//!
//! The library is loaded dynamically with `libloading` rather than linked at
//! build time, so the application still builds and runs without the DLL and
//! falls back to the Tier 1 player (ADR-0020). All `unsafe` FFI calls in this
//! module are confined behind the safe methods of [`MpvHandle`].

use std::ffi::{CStr, CString, c_char, c_double, c_int, c_ulong, c_void};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use libloading::Library;

use crate::state::{MAX_NATIVE_TRACKS, Probe, RawTrack, RawTrackKind};

/// File name of the libmpv runtime DLL loaded by this backend.
pub const LIBMPV_DLL_NAME: &str = "libmpv-2.dll";

/// Client API major version this backend was written against.
pub const SUPPORTED_API_MAJOR: u32 = 2;

const MPV_FORMAT_STRING: c_int = 1;
const MPV_FORMAT_FLAG: c_int = 3;
const MPV_FORMAT_INT64: c_int = 4;
const MPV_FORMAT_DOUBLE: c_int = 5;

const MPV_EVENT_NONE: c_int = 0;
const MPV_EVENT_SHUTDOWN: c_int = 1;
const MPV_EVENT_COMMAND_REPLY: c_int = 5;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;

const INVALID_CSTRING: c_int = -1000;
const MAX_SAFE_MILLIS_F64: f64 = 9_007_199_254_740_992.0;

/// Reason loading or resolving `libmpv-2.dll` failed.
#[derive(Debug)]
pub enum LoadError {
    /// No candidate DLL path exists on disk.
    NotFound(Vec<PathBuf>),
    /// The DLL exists but could not be loaded or lacks an expected export.
    Library {
        /// Path that failed to load.
        path: PathBuf,
        /// Human-readable loader or symbol error.
        detail: String,
    },
    /// The DLL exposes a client API major version other than 2.
    IncompatibleApi {
        /// Path of the incompatible DLL.
        path: PathBuf,
        /// Client API major version reported by `mpv_client_api_version`.
        major: u32,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(paths) => {
                let listed: Vec<String> = paths
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect();
                write!(formatter, "libmpv not found (tried: {})", listed.join(", "))
            }
            Self::Library { path, detail } => {
                write!(formatter, "cannot load {}: {detail}", path.display())
            }
            Self::IncompatibleApi { path, major } => write!(
                formatter,
                "{} exposes unsupported libmpv client API major version {major}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for LoadError {}

type MpvClientApiVersion = unsafe extern "C" fn() -> c_ulong;
type MpvCreate = unsafe extern "C" fn() -> *mut c_void;
type MpvInitialize = unsafe extern "C" fn(*mut c_void) -> c_int;
type MpvTerminateDestroy = unsafe extern "C" fn(*mut c_void);
type MpvSetOptionString = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type MpvSetProperty = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int;
type MpvSetPropertyAsync =
    unsafe extern "C" fn(*mut c_void, u64, *const c_char, c_int, *mut c_void) -> c_int;
type MpvGetProperty = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int;
type MpvGetPropertyString = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char;
type MpvFree = unsafe extern "C" fn(*mut c_void);
type MpvCommandAsync = unsafe extern "C" fn(*mut c_void, u64, *const *const c_char) -> c_int;
type MpvWaitEvent = unsafe extern "C" fn(*mut c_void, c_double) -> *const MpvEventRaw;
type MpvErrorString = unsafe extern "C" fn(c_int) -> *const c_char;

#[repr(C)]
struct MpvEventRaw {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
    playlist_insert_id: i64,
    playlist_insert_num_entries: c_int,
}

/// Coarse event copied out of `mpv_wait_event` before the next call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MpvEvent {
    /// The mpv client handle is shutting down.
    Shutdown,
    /// A file finished loading and its tracks are available.
    FileLoaded,
    /// Playback (re)started after loading or a seek.
    PlaybackRestart,
    /// Reply to an asynchronous command or property request.
    CommandReply {
        /// Caller-supplied correlation value.
        userdata: u64,
        /// Negative mpv error code on failure.
        error: c_int,
    },
    /// The current playlist entry ended.
    EndFile {
        /// `mpv_end_file_reason` value.
        reason: c_int,
        /// Negative mpv error code for error ends.
        error: c_int,
    },
    /// Any other event type (ignored by the backend).
    Other,
}

/// mpv end-file reason code for end of file (`MPV_END_FILE_REASON_EOF`).
pub(crate) const END_FILE_REASON_EOF: c_int = 0;
/// mpv end-file reason code for playback errors (`MPV_END_FILE_REASON_ERROR`).
pub(crate) const END_FILE_REASON_ERROR: c_int = 4;

/// Loaded `libmpv-2.dll` plus resolved function pointers.
pub(crate) struct MpvLib {
    // Kept last so the library outlives every call made through the pointers.
    _library: Library,
    client_api_version: MpvClientApiVersion,
    create: MpvCreate,
    initialize: MpvInitialize,
    terminate_destroy: MpvTerminateDestroy,
    set_option_string: MpvSetOptionString,
    set_property: MpvSetProperty,
    set_property_async: MpvSetPropertyAsync,
    get_property: MpvGetProperty,
    get_property_string: MpvGetPropertyString,
    free: MpvFree,
    command_async: MpvCommandAsync,
    wait_event: MpvWaitEvent,
    #[allow(dead_code)]
    error_string: MpvErrorString,
}

impl MpvLib {
    /// Searches the documented locations and loads the first compatible DLL.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] when no candidate exists, the library cannot be
    /// loaded or resolved, or its client API major version is not 2.
    pub fn load() -> Result<Arc<Self>, LoadError> {
        let candidates = candidate_paths();
        let existing: Vec<PathBuf> = candidates
            .iter()
            .filter(|path| path.is_file())
            .cloned()
            .collect();
        if existing.is_empty() {
            return Err(LoadError::NotFound(candidates));
        }
        let mut last_error = None;
        for path in existing {
            match Self::load_from(&path) {
                Ok(library) => {
                    // SAFETY: `mpv_client_api_version` takes no arguments and
                    // may be called before any mpv handle exists.
                    // `mpv_client_api_version` returns `unsigned long`, which is
                    // a 32-bit `u32` on Windows (`c_ulong`).
                    let version: u32 = unsafe { (library.client_api_version)() };
                    let major = version >> 16;
                    if major == SUPPORTED_API_MAJOR {
                        return Ok(Arc::new(library));
                    }
                    last_error = Some(LoadError::IncompatibleApi { path, major });
                }
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error.unwrap_or_else(|| LoadError::NotFound(candidate_paths())))
    }

    fn load_from(path: &Path) -> Result<Self, LoadError> {
        // SAFETY: loading a DLL runs its initializers; the path is either the
        // operator-provided `SWARM_LIBMPV_PATH` or a fixed file beside the
        // application executable.
        let library = unsafe { Library::new(path) }.map_err(|error| LoadError::Library {
            path: path.to_path_buf(),
            detail: error.to_string(),
        })?;
        let client_api_version =
            resolve::<MpvClientApiVersion>(&library, path, b"mpv_client_api_version\0")?;
        let create = resolve::<MpvCreate>(&library, path, b"mpv_create\0")?;
        let initialize = resolve::<MpvInitialize>(&library, path, b"mpv_initialize\0")?;
        let terminate_destroy =
            resolve::<MpvTerminateDestroy>(&library, path, b"mpv_terminate_destroy\0")?;
        let set_option_string =
            resolve::<MpvSetOptionString>(&library, path, b"mpv_set_option_string\0")?;
        let set_property = resolve::<MpvSetProperty>(&library, path, b"mpv_set_property\0")?;
        let set_property_async =
            resolve::<MpvSetPropertyAsync>(&library, path, b"mpv_set_property_async\0")?;
        let get_property = resolve::<MpvGetProperty>(&library, path, b"mpv_get_property\0")?;
        let get_property_string =
            resolve::<MpvGetPropertyString>(&library, path, b"mpv_get_property_string\0")?;
        let free = resolve::<MpvFree>(&library, path, b"mpv_free\0")?;
        let command_async = resolve::<MpvCommandAsync>(&library, path, b"mpv_command_async\0")?;
        let wait_event = resolve::<MpvWaitEvent>(&library, path, b"mpv_wait_event\0")?;
        let error_string = resolve::<MpvErrorString>(&library, path, b"mpv_error_string\0")?;
        Ok(Self {
            _library: library,
            client_api_version,
            create,
            initialize,
            terminate_destroy,
            set_option_string,
            set_property,
            set_property_async,
            get_property,
            get_property_string,
            free,
            command_async,
            wait_event,
            error_string,
        })
    }

    /// Creates a new uninitialized mpv client handle.
    pub(crate) fn create(self: &Arc<Self>) -> Option<MpvHandle> {
        // SAFETY: `mpv_create` takes no arguments and returns an owned handle
        // or NULL on allocation failure.
        let raw = unsafe { (self.create)() };
        if raw.is_null() {
            return None;
        }
        Some(MpvHandle {
            lib: Arc::clone(self),
            raw,
        })
    }
}

fn resolve<T: Copy>(library: &Library, path: &Path, symbol: &'static [u8]) -> Result<T, LoadError> {
    // SAFETY: every symbol name is a NUL-terminated libmpv C export and `T` is
    // the matching function pointer type.
    let resolved = unsafe { library.get::<T>(symbol) }.map_err(|error| LoadError::Library {
        path: path.to_path_buf(),
        detail: format!("{}: {error}", String::from_utf8_lossy(symbol)),
    })?;
    Ok(*resolved)
}

/// Candidate DLL locations in priority order.
///
/// 1. `SWARM_LIBMPV_PATH` (a DLL file or a directory containing the DLL)
/// 2. `libmpv-2.dll` beside the application executable
/// 3. `resources/libmpv-2.dll` beside the application executable
fn candidate_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(configured) = std::env::var_os("SWARM_LIBMPV_PATH")
        && !configured.is_empty()
    {
        let configured = PathBuf::from(configured);
        if configured.is_dir() {
            paths.push(configured.join(LIBMPV_DLL_NAME));
        } else {
            paths.push(configured);
        }
    }
    if let Ok(executable) = std::env::current_exe()
        && let Some(directory) = executable.parent()
    {
        paths.push(directory.join(LIBMPV_DLL_NAME));
        paths.push(directory.join("resources").join(LIBMPV_DLL_NAME));
    }
    let mut deduped: Vec<PathBuf> = Vec::new();
    for path in paths {
        if !deduped.contains(&path) {
            deduped.push(path);
        }
    }
    deduped
}

/// Owning wrapper around one `mpv_handle`.
///
/// The client API is thread-safe; callers guard the handle with the session's
/// `RwLock` so destruction (`terminate_destroy`) never overlaps another call.
pub(crate) struct MpvHandle {
    lib: Arc<MpvLib>,
    raw: *mut c_void,
}

// SAFETY: libmpv documents that its client API is thread-safe. This crate
// guards every call and the final destroy with a session `RwLock`, so sending
// the opaque handle between threads is sound.
unsafe impl Send for MpvHandle {}
// SAFETY: see the `Send` implementation above.
unsafe impl Sync for MpvHandle {}

impl MpvHandle {
    /// Sets an option before `mpv_initialize`.
    pub(crate) fn set_option(&self, name: &str, value: &str) -> Result<(), c_int> {
        let name = cstring(name)?;
        let value = cstring(value)?;
        // SAFETY: both strings are valid NUL-terminated C strings for the
        // duration of the call and the handle is live.
        let code = unsafe { (self.lib.set_option_string)(self.raw, name.as_ptr(), value.as_ptr()) };
        if code < 0 { Err(code) } else { Ok(()) }
    }

    /// Initializes the client handle and starts the playback core thread.
    pub(crate) fn initialize(&self) -> Result<(), c_int> {
        // SAFETY: the handle was created by `mpv_create` and is live.
        let code = unsafe { (self.lib.initialize)(self.raw) };
        if code < 0 { Err(code) } else { Ok(()) }
    }

    /// Sets a boolean property synchronously (used only while the core is idle).
    pub(crate) fn set_property_flag(&self, name: &str, value: bool) -> Result<(), c_int> {
        let name = cstring(name)?;
        let mut raw: c_int = c_int::from(value);
        // SAFETY: `raw` is a valid `int` for MPV_FORMAT_FLAG and the handle is
        // live; mpv reads the value during the call.
        let code = unsafe {
            (self.lib.set_property)(
                self.raw,
                name.as_ptr(),
                MPV_FORMAT_FLAG,
                (&raw mut raw).cast::<c_void>(),
            )
        };
        if code < 0 { Err(code) } else { Ok(()) }
    }

    /// Queues an asynchronous boolean property write.
    pub(crate) fn set_property_async_flag(
        &self,
        userdata: u64,
        name: &str,
        value: bool,
    ) -> Result<(), c_int> {
        let name = cstring(name)?;
        let mut raw: c_int = c_int::from(value);
        // SAFETY: libmpv copies the value before returning; the handle is live.
        let code = unsafe {
            (self.lib.set_property_async)(
                self.raw,
                userdata,
                name.as_ptr(),
                MPV_FORMAT_FLAG,
                (&raw mut raw).cast::<c_void>(),
            )
        };
        if code < 0 { Err(code) } else { Ok(()) }
    }

    /// Queues an asynchronous integer property write.
    pub(crate) fn set_property_async_int64(
        &self,
        userdata: u64,
        name: &str,
        value: i64,
    ) -> Result<(), c_int> {
        let name = cstring(name)?;
        let mut raw = value;
        // SAFETY: libmpv copies the value before returning; the handle is live.
        let code = unsafe {
            (self.lib.set_property_async)(
                self.raw,
                userdata,
                name.as_ptr(),
                MPV_FORMAT_INT64,
                (&raw mut raw).cast::<c_void>(),
            )
        };
        if code < 0 { Err(code) } else { Ok(()) }
    }

    /// Queues an asynchronous string property write.
    pub(crate) fn set_property_async_string(
        &self,
        userdata: u64,
        name: &str,
        value: &str,
    ) -> Result<(), c_int> {
        let name = cstring(name)?;
        let value = cstring(value)?;
        // `MPV_FORMAT_STRING` takes the address of a `char *` variable (see
        // `include/mpv/client.h`), not the string pointer itself. libmpv copies
        // the string before returning, so `value` only needs to outlive this
        // call.
        let mut raw: *const c_char = value.as_ptr();
        // SAFETY: `raw` points to the NUL-terminated string for the duration of
        // the call, `&mut raw` is a valid `char **` slot for MPV_FORMAT_STRING,
        // and the handle is live.
        let code = unsafe {
            (self.lib.set_property_async)(
                self.raw,
                userdata,
                name.as_ptr(),
                MPV_FORMAT_STRING,
                (&raw mut raw).cast::<c_void>(),
            )
        };
        if code < 0 { Err(code) } else { Ok(()) }
    }

    /// Queues an asynchronous command with pre-split arguments.
    pub(crate) fn command_async(&self, userdata: u64, args: &[&str]) -> Result<(), c_int> {
        let mut owned = Vec::with_capacity(args.len());
        for arg in args {
            owned.push(cstring(arg)?);
        }
        let mut pointers: Vec<*const c_char> = owned.iter().map(|arg| arg.as_ptr()).collect();
        pointers.push(std::ptr::null());
        // SAFETY: `pointers` is a NULL-terminated array of valid C strings and
        // libmpv copies the arguments before returning.
        let code = unsafe { (self.lib.command_async)(self.raw, userdata, pointers.as_ptr()) };
        if code < 0 { Err(code) } else { Ok(()) }
    }

    /// Reads a boolean property; `None` when the property is unavailable.
    pub(crate) fn get_flag(&self, name: &str) -> Option<bool> {
        let name = CString::new(name).ok()?;
        let mut raw: c_int = 0;
        // SAFETY: `raw` is a valid `int` output slot for MPV_FORMAT_FLAG and
        // the handle is live.
        let code = unsafe {
            (self.lib.get_property)(
                self.raw,
                name.as_ptr(),
                MPV_FORMAT_FLAG,
                (&raw mut raw).cast::<c_void>(),
            )
        };
        (code >= 0).then_some(raw != 0)
    }

    /// Reads a 64-bit integer property; `None` when unavailable.
    pub(crate) fn get_int64(&self, name: &str) -> Option<i64> {
        let name = CString::new(name).ok()?;
        let mut raw: i64 = 0;
        // SAFETY: `raw` is a valid `int64_t` output slot for MPV_FORMAT_INT64
        // and the handle is live.
        let code = unsafe {
            (self.lib.get_property)(
                self.raw,
                name.as_ptr(),
                MPV_FORMAT_INT64,
                (&raw mut raw).cast::<c_void>(),
            )
        };
        (code >= 0).then_some(raw)
    }

    /// Reads a floating-point property; `None` when unavailable.
    pub(crate) fn get_double(&self, name: &str) -> Option<f64> {
        let name = CString::new(name).ok()?;
        let mut raw: c_double = 0.0;
        // SAFETY: `raw` is a valid `double` output slot for MPV_FORMAT_DOUBLE
        // and the handle is live.
        let code = unsafe {
            (self.lib.get_property)(
                self.raw,
                name.as_ptr(),
                MPV_FORMAT_DOUBLE,
                (&raw mut raw).cast::<c_void>(),
            )
        };
        (code >= 0).then_some(raw)
    }

    /// Reads a UTF-8 string property; `None` when unavailable or not UTF-8.
    pub(crate) fn get_string(&self, name: &str) -> Option<String> {
        let name = CString::new(name).ok()?;
        // SAFETY: the handle is live and the property name is a valid C string.
        let raw = unsafe { (self.lib.get_property_string)(self.raw, name.as_ptr()) };
        if raw.is_null() {
            return None;
        }
        // SAFETY: libmpv returns a NUL-terminated string owned by the caller
        // until it is released with `mpv_free`.
        let text = unsafe { CStr::from_ptr(raw) }
            .to_str()
            .ok()
            .map(str::to_owned);
        // SAFETY: `raw` came from `mpv_get_property_string` and is freed once.
        unsafe { (self.lib.free)(raw.cast::<c_void>()) };
        text
    }

    /// Waits up to `timeout_secs` for the next client event.
    pub(crate) fn wait_event(&self, timeout_secs: f64) -> Option<MpvEvent> {
        // SAFETY: the handle is live and the event pointer (when non-NULL) is
        // valid until the next `mpv_wait_event` call on this handle.
        let pointer = unsafe { (self.lib.wait_event)(self.raw, timeout_secs) };
        if pointer.is_null() {
            return None;
        }
        // SAFETY: see above; only copied values escape this block.
        let event = unsafe { &*pointer };
        match event.event_id {
            MPV_EVENT_NONE => None,
            MPV_EVENT_SHUTDOWN => Some(MpvEvent::Shutdown),
            MPV_EVENT_FILE_LOADED => Some(MpvEvent::FileLoaded),
            MPV_EVENT_PLAYBACK_RESTART => Some(MpvEvent::PlaybackRestart),
            MPV_EVENT_COMMAND_REPLY => Some(MpvEvent::CommandReply {
                userdata: event.reply_userdata,
                error: event.error,
            }),
            MPV_EVENT_END_FILE => {
                if event.data.is_null() {
                    return Some(MpvEvent::Other);
                }
                // SAFETY: `mpv_event.data` points to an `mpv_event_end_file`
                // for MPV_EVENT_END_FILE; fields are copied immediately.
                let end = unsafe { &*event.data.cast::<MpvEventEndFile>() };
                Some(MpvEvent::EndFile {
                    reason: end.reason,
                    error: end.error,
                })
            }
            _ => Some(MpvEvent::Other),
        }
    }

    /// Terminates the playback core and releases the client handle.
    ///
    /// Consumes the wrapper so the raw handle cannot be used afterwards. This
    /// may block until libmpv tears down (bounded in practice by the session's
    /// network timeout); callers run it on the session reaper thread.
    pub(crate) fn terminate_destroy(self) {
        // SAFETY: `self` is the sole owner of `raw`; the session's write lock
        // guarantees no other thread is inside an API call on this handle.
        unsafe { (self.lib.terminate_destroy)(self.raw) };
        // `self.lib` drops after the call, keeping the DLL loaded until mpv
        // has fully shut down.
    }
}

fn cstring(value: &str) -> Result<CString, c_int> {
    CString::new(value).map_err(|_| INVALID_CSTRING)
}

/// Reads the subset of libmpv properties needed to build a backend snapshot.
///
/// Blocking property reads run only on the session poller thread so command
/// and event processing never wait for a busy playback core.
pub(crate) fn read_probe(handle: &MpvHandle) -> Probe {
    Probe {
        pause: handle.get_flag("pause").unwrap_or(false),
        paused_for_cache: handle.get_flag("paused-for-cache").unwrap_or(false),
        seeking: handle.get_flag("seeking").unwrap_or(false),
        eof_reached: handle.get_flag("eof-reached").unwrap_or(false),
        idle_active: handle.get_flag("idle-active").unwrap_or(false),
        position_ms: handle.get_double("time-pos").map_or(0, seconds_to_ms),
        duration_ms: handle.get_double("duration").map_or(0, seconds_to_ms),
        tracks: read_tracks(handle),
    }
}

fn read_tracks(handle: &MpvHandle) -> Vec<RawTrack> {
    let Some(count) = handle.get_int64("track-list/count") else {
        return Vec::new();
    };
    let max_tracks = i64::try_from(MAX_NATIVE_TRACKS).unwrap_or(i64::MAX);
    let count = usize::try_from(count.clamp(0, max_tracks)).unwrap_or(0);
    let mut tracks = Vec::with_capacity(count);
    for index in 0..count {
        let prefix = format!("track-list/{index}");
        let Some(id) = handle.get_int64(&format!("{prefix}/id")) else {
            continue;
        };
        let Some(kind) = handle
            .get_string(&format!("{prefix}/type"))
            .as_deref()
            .and_then(raw_track_kind)
        else {
            continue;
        };
        tracks.push(RawTrack {
            id,
            kind,
            title: handle
                .get_string(&format!("{prefix}/title"))
                .unwrap_or_default(),
            language: handle
                .get_string(&format!("{prefix}/lang"))
                .unwrap_or_default(),
            codec: handle
                .get_string(&format!("{prefix}/codec"))
                .unwrap_or_default(),
            selected: handle
                .get_flag(&format!("{prefix}/selected"))
                .unwrap_or(false),
            external: handle
                .get_flag(&format!("{prefix}/external"))
                .unwrap_or(false),
            albumart: handle
                .get_flag(&format!("{prefix}/albumart"))
                .unwrap_or(false),
            external_filename: handle.get_string(&format!("{prefix}/external-filename")),
        });
    }
    tracks
}

fn raw_track_kind(value: &str) -> Option<RawTrackKind> {
    match value {
        "video" => Some(RawTrackKind::Video),
        "audio" => Some(RawTrackKind::Audio),
        "sub" | "subtitle" => Some(RawTrackKind::Subtitle),
        _ => None,
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn seconds_to_ms(seconds: f64) -> u64 {
    if !seconds.is_finite() || seconds <= 0.0 {
        return 0;
    }
    let millis = (seconds * 1000.0).round();
    if millis >= MAX_SAFE_MILLIS_F64 {
        9_007_199_254_740_992
    } else {
        millis as u64
    }
}
