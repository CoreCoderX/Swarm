//! Swarm native player bridge for Windows: a runtime-loaded libmpv backend
//! (ADR-0004, ADR-0020).
//!
//! On Windows this crate locates `libmpv-2.dll` at runtime (never at build
//! time), embeds libmpv's video output in a per-session owned popup window
//! positioned over the player dialog's placeholder, and exposes a
//! [`PlayerBackend`] the shell injects into `swarm-core`. When the DLL is
//! absent or incompatible, [`WindowsPlayer::try_available`] returns `None` and
//! the application keeps using the Tier 1 HTML player.
//!
//! The [`state`] module holds all platform-independent snapshot, track, and
//! event logic and is compiled and tested on every operating system. On
//! non-Windows targets the crate exports a stub `WindowsPlayer` whose
//! `try_available` always returns `None`.
//!
//! This is the single workspace crate permitted to use `unsafe` (see its
//! `Cargo.toml` and ADR-0020). `unsafe` is confined to the Windows-only
//! `mpv` (dynamic DLL calls) and `window` (Win32 popup window) modules.

#![warn(missing_docs)]

use std::sync::Arc;

#[cfg(target_os = "windows")]
mod backend;
#[cfg(target_os = "windows")]
mod mpv;
pub mod state;
#[cfg(target_os = "windows")]
mod window;

pub use state::SurfaceRect;

/// Schedules work on the thread that owns the main application window.
///
/// Returns `false` when the UI event loop is no longer accepting tasks.
pub type MainThreadDispatch = Arc<dyn Fn(Box<dyn FnOnce() + Send + 'static>) -> bool + Send + Sync>;

#[cfg(target_os = "windows")]
pub use backend::WindowsPlayer;

#[cfg(not(target_os = "windows"))]
pub use stub::WindowsPlayer;

#[cfg(not(target_os = "windows"))]
mod stub {
    use std::marker::PhantomData;
    use std::sync::Arc;

    use async_trait::async_trait;
    use swarm_stream::{
        PlayerBackend, PlayerBackendKind, PlayerError, PlayerEvent, PlayerLoadRequest,
        PlayerSnapshot,
    };

    use crate::{MainThreadDispatch, SurfaceRect};

    /// Stub of the Windows libmpv player for non-Windows targets.
    ///
    /// Every constructor returns `None`/an unsupported error, so only Windows
    /// ever injects a native libmpv backend.
    pub struct WindowsPlayer {
        _unsupported: PhantomData<()>,
    }

    impl WindowsPlayer {
        /// Always `None`: the libmpv backend only exists on Windows.
        #[must_use]
        pub fn try_available(
            _main_hwnd: isize,
            _dispatch: MainThreadDispatch,
        ) -> Option<Arc<Self>> {
            None
        }

        /// Returns a backend that rejects every command as unsupported.
        #[must_use]
        pub fn backend(self: &Arc<Self>) -> Arc<dyn PlayerBackend> {
            Arc::new(UnsupportedBackend)
        }

        /// Ignores surface reports on non-Windows targets.
        pub fn set_surface(&self, _rect: Option<SurfaceRect>) {}
    }

    struct UnsupportedBackend;

    fn unsupported() -> PlayerError {
        PlayerError::new("unsupported_platform")
    }

    #[async_trait]
    impl PlayerBackend for UnsupportedBackend {
        fn kind(&self) -> PlayerBackendKind {
            PlayerBackendKind::WindowsLibmpv
        }

        async fn load(&self, _request: PlayerLoadRequest) -> Result<(), PlayerError> {
            Err(unsupported())
        }

        async fn play(&self) -> Result<(), PlayerError> {
            Err(unsupported())
        }

        async fn pause(&self) -> Result<(), PlayerError> {
            Err(unsupported())
        }

        async fn seek(&self, _position_ms: u64) -> Result<(), PlayerError> {
            Err(unsupported())
        }

        async fn select_audio(&self, _track_id: &str) -> Result<(), PlayerError> {
            Err(unsupported())
        }

        async fn select_subtitle(&self, _track_id: Option<&str>) -> Result<(), PlayerError> {
            Err(unsupported())
        }

        async fn stop(&self) -> Result<(), PlayerError> {
            Err(unsupported())
        }

        fn snapshot(&self) -> PlayerSnapshot {
            PlayerSnapshot::default()
        }

        fn drain_events(&self) -> Vec<PlayerEvent> {
            Vec::new()
        }
    }
}
