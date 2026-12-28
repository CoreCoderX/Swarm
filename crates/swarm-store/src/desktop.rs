//! Desktop OS-keychain implementation of [`SecretStore`].
//!
//! Links `keyring-core` to each platform's maintained credential store:
//! Keychain Services on macOS (`apple-native-keyring-store`), Credential
//! Manager on Windows (`windows-native-keyring-store`), and Secret Service on
//! Linux (`zbus-secret-service-keyring-store` over zbus 6). The module is
//! compiled only on desktop targets; Android has no implementation here (T7.1
//! adds Android Keystore) and there is no plaintext fallback.

use std::sync::LazyLock;

use async_trait::async_trait;
use swarm_domain::Secret;

use crate::error::SecretError;
use crate::secret::{SecretKey, SecretStore, validate_secret_value};

/// Keychain service name used by default (the provisional bundle identifier).
pub const KEYCHAIN_SERVICE: &str = "dev.swarm.client";

const MAX_SERVICE_CHARS: usize = 128;

/// OS-keychain [`SecretStore`] for Windows, macOS, and Linux.
///
/// Every operation runs on Tokio's blocking pool because platform keychain
/// calls are synchronous and may prompt or wait on the desktop session.
#[derive(Debug, Clone)]
pub struct DesktopSecretStore {
    service: String,
}

impl DesktopSecretStore {
    /// Creates a store using [`KEYCHAIN_SERVICE`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            service: KEYCHAIN_SERVICE.to_owned(),
        }
    }

    /// Creates a store using an explicit keychain service name.
    ///
    /// Useful for isolated test namespaces and separate profiles. The service
    /// must be non-empty, at most 128 characters, and contain no control
    /// characters.
    pub fn with_service(service: impl Into<String>) -> Result<Self, SecretError> {
        let service = service.into();
        if service.is_empty()
            || service.chars().count() > MAX_SERVICE_CHARS
            || service.chars().any(char::is_control)
        {
            return Err(SecretError::InvalidValue { rule: "service" });
        }
        Ok(Self { service })
    }

    /// Returns the keychain service name.
    #[must_use]
    pub fn service(&self) -> &str {
        &self.service
    }
}

impl Default for DesktopSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl SecretStore for DesktopSecretStore {
    async fn store(&self, key: &SecretKey, value: &Secret<String>) -> Result<(), SecretError> {
        validate_secret_value(value)?;
        let service = self.service.clone();
        let account = key.as_str().to_owned();
        let secret = value.expose_secret().clone();
        run_blocking("store", move || {
            ensure_store("store")?;
            let entry = keyring_core::Entry::new(&service, &account)
                .map_err(|error| map_keyring_error("store", &error))?;
            entry
                .set_password(&secret)
                .map_err(|error| map_keyring_error("store", &error))
        })
        .await
    }

    async fn load(&self, key: &SecretKey) -> Result<Option<Secret<String>>, SecretError> {
        let service = self.service.clone();
        let account = key.as_str().to_owned();
        run_blocking("load", move || {
            ensure_store("load")?;
            let entry = keyring_core::Entry::new(&service, &account)
                .map_err(|error| map_keyring_error("load", &error))?;
            match entry.get_password() {
                Ok(password) => Ok(Some(Secret::new(password))),
                Err(keyring_core::Error::NoEntry) => Ok(None),
                Err(error) => Err(map_keyring_error("load", &error)),
            }
        })
        .await
    }

    async fn delete(&self, key: &SecretKey) -> Result<(), SecretError> {
        let service = self.service.clone();
        let account = key.as_str().to_owned();
        run_blocking("delete", move || {
            ensure_store("delete")?;
            let entry = keyring_core::Entry::new(&service, &account)
                .map_err(|error| map_keyring_error("delete", &error))?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
                Err(error) => Err(map_keyring_error("delete", &error)),
            }
        })
        .await
    }
}

async fn run_blocking<T, F>(operation: &'static str, work: F) -> Result<T, SecretError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, SecretError> + Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| SecretError::Task { operation })?
}

/// Installs the platform credential store as `keyring-core`'s default once
/// per process. Initialization errors are cached and mapped per operation.
static STORE_INIT: LazyLock<Result<(), KeyringFailure>> = LazyLock::new(|| {
    #[cfg(target_os = "windows")]
    let store = windows_native_keyring_store::Store::new();
    #[cfg(target_os = "macos")]
    let store = apple_native_keyring_store::keychain::Store::new();
    #[cfg(target_os = "linux")]
    let store = zbus_secret_service_keyring_store::Store::new();
    let store = store.map_err(|error| classify_keyring_error(&error))?;
    keyring_core::set_default_store(store);
    Ok(())
});

fn ensure_store(operation: &'static str) -> Result<(), SecretError> {
    match &*STORE_INIT {
        Ok(()) => Ok(()),
        Err(failure) => Err(failure.into_secret_error(operation)),
    }
}

/// Redacted classification of a keyring failure; carries no backend text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyringFailure {
    Unavailable,
    AccessDenied,
    CorruptEntry,
    Ambiguous,
    Unsupported,
    InvalidValue(&'static str),
}

impl KeyringFailure {
    const fn into_secret_error(self, operation: &'static str) -> SecretError {
        match self {
            Self::Unavailable => SecretError::Unavailable { operation },
            Self::AccessDenied => SecretError::AccessDenied { operation },
            Self::CorruptEntry => SecretError::CorruptEntry { operation },
            Self::Ambiguous => SecretError::Ambiguous { operation },
            Self::Unsupported => SecretError::Unsupported { operation },
            Self::InvalidValue(rule) => SecretError::InvalidValue { rule },
        }
    }
}

/// Maps a keyring error to a typed token error, discarding backend text.
///
/// `NoDefaultStore`, `PlatformFailure`, `NoEntry`, and unknown future variants
/// all mean the keychain could not service the request; the wildcard arm
/// keeps this mapping total without exposing the backend error.
fn classify_keyring_error(error: &keyring_core::Error) -> KeyringFailure {
    match error {
        keyring_core::Error::NoStorageAccess(_) => KeyringFailure::AccessDenied,
        keyring_core::Error::BadEncoding(_)
        | keyring_core::Error::BadDataFormat(..)
        | keyring_core::Error::BadStoreFormat(_) => KeyringFailure::CorruptEntry,
        keyring_core::Error::TooLong(_, _) => KeyringFailure::InvalidValue("platform_limit"),
        keyring_core::Error::Invalid(_, _) => KeyringFailure::InvalidValue("platform_rejected"),
        keyring_core::Error::Ambiguous(_) => KeyringFailure::Ambiguous,
        keyring_core::Error::NotSupportedByStore(_) => KeyringFailure::Unsupported,
        _ => KeyringFailure::Unavailable,
    }
}

/// Maps a keyring error to a typed token error for `operation`.
fn map_keyring_error(operation: &'static str, error: &keyring_core::Error) -> SecretError {
    classify_keyring_error(error).into_secret_error(operation)
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    use std::sync::atomic::{AtomicU64, Ordering};
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    use std::time::{SystemTime, UNIX_EPOCH};

    use swarm_domain::Secret;

    use super::{DesktopSecretStore, KEYCHAIN_SERVICE, map_keyring_error};
    use crate::error::SecretError;
    use crate::secret::{SecretKey, SecretStore, validate_secret_value};

    const CANARY: &str = "sk-canary-never-log-this-value";

    #[test]
    fn default_service_is_the_bundle_identifier() {
        let store = DesktopSecretStore::new();
        assert_eq!(store.service(), KEYCHAIN_SERVICE);
        assert_eq!(DesktopSecretStore::default().service(), KEYCHAIN_SERVICE);
    }

    #[test]
    fn explicit_service_names_are_validated() {
        assert!(DesktopSecretStore::with_service("test.profile").is_ok());
        assert!(matches!(
            DesktopSecretStore::with_service(""),
            Err(SecretError::InvalidValue { rule: "service" })
        ));
        assert!(DesktopSecretStore::with_service("bad\nservice").is_err());
        assert!(DesktopSecretStore::with_service("s".repeat(129)).is_err());
    }

    #[test]
    fn keyring_errors_map_to_redacted_tokens() {
        let platform = || Box::new(std::io::Error::other(CANARY)) as Box<dyn Error + Send + Sync>;
        let cases = [
            (
                keyring_core::Error::NoDefaultStore,
                SecretError::Unavailable { operation: "load" },
            ),
            (
                keyring_core::Error::PlatformFailure(platform()),
                SecretError::Unavailable { operation: "load" },
            ),
            (
                keyring_core::Error::NoEntry,
                SecretError::Unavailable { operation: "load" },
            ),
            (
                keyring_core::Error::NoStorageAccess(platform()),
                SecretError::AccessDenied { operation: "load" },
            ),
            (
                keyring_core::Error::BadEncoding(CANARY.as_bytes().to_vec()),
                SecretError::CorruptEntry { operation: "load" },
            ),
            (
                keyring_core::Error::BadDataFormat(CANARY.as_bytes().to_vec(), platform()),
                SecretError::CorruptEntry { operation: "load" },
            ),
            (
                keyring_core::Error::BadStoreFormat(CANARY.to_owned()),
                SecretError::CorruptEntry { operation: "load" },
            ),
            (
                keyring_core::Error::TooLong("password".to_owned(), 10),
                SecretError::InvalidValue {
                    rule: "platform_limit",
                },
            ),
            (
                keyring_core::Error::Invalid("service".to_owned(), CANARY.to_owned()),
                SecretError::InvalidValue {
                    rule: "platform_rejected",
                },
            ),
            (
                keyring_core::Error::Ambiguous(Vec::new()),
                SecretError::Ambiguous { operation: "load" },
            ),
            (
                keyring_core::Error::NotSupportedByStore(CANARY.to_owned()),
                SecretError::Unsupported { operation: "load" },
            ),
        ];
        for (input, expected) in cases {
            let mapped = map_keyring_error("load", &input);
            assert_eq!(mapped, expected);
            let rendered = format!("{mapped:?} {mapped}");
            assert!(!rendered.contains(CANARY));
        }
    }

    #[test]
    fn store_rejects_invalid_values_before_touching_the_keychain() {
        let store =
            DesktopSecretStore::with_service("dev.swarm.client.invalid-test").expect("store");
        let key = SecretKey::new("prowlarr.api_key").expect("key");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let empty = runtime
            .block_on(store.store(&key, &Secret::new(String::new())))
            .expect_err("empty secret rejected");
        assert!(matches!(empty, SecretError::InvalidValue { rule: "empty" }));
        assert!(validate_secret_value(&Secret::new(CANARY.to_owned())).is_ok());
    }

    /// Live roundtrip against the real desktop keychain.
    ///
    /// Runs on Windows and macOS where the OS keychain is available to the
    /// logged-in user in headless test sessions. Linux CI runners have no
    /// Secret Service daemon, so the Linux live check is a documented human
    /// verification step (PROGRESS.md T1.3 / T3.4).
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    #[test]
    fn live_keychain_roundtrip_stores_loads_and_deletes() {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        let service = format!(
            "dev.swarm.client.test.{}.{nanos}.{sequence}",
            std::process::id()
        );
        let store = DesktopSecretStore::with_service(service).expect("test store");
        let key = SecretKey::new("prowlarr.api_key").expect("key");
        runtime.block_on(async {
            assert_eq!(store.load(&key).await.expect("initial load"), None);
            store
                .store(&key, &Secret::new(CANARY.to_owned()))
                .await
                .expect("store secret");
            let loaded = store
                .load(&key)
                .await
                .expect("load secret")
                .expect("secret present");
            assert_eq!(loaded.expose_secret(), CANARY);
            store.delete(&key).await.expect("delete secret");
            assert_eq!(store.load(&key).await.expect("load after delete"), None);
            // Deleting an absent entry is a no-op.
            store.delete(&key).await.expect("idempotent delete");
        });
    }
}
