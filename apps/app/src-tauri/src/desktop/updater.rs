//! Desktop updater backend backed by `tauri-plugin-updater` and `reqwest`.
//!
//! The plugin provides manifest parsing, minisign signature verification, and
//! platform installers. Swarm owns the download path so the artifact is capped,
//! cancellable, and sent through the configured proxy/interface policy instead
//! of the plugin's uncapped downloader. Compile-time environment values
//! provision the public key and per-channel endpoints; missing or invalid
//! values fail closed as `Unconfigured`.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use reqwest::header::ACCEPT;
use swarm_core::{NetworkSettings, UpdateChannel};
use swarm_domain::AppError;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use swarm_ipc::update::RULE_UPDATE_INTERFACE_UNSUPPORTED;
use swarm_ipc::update::{
    RULE_UPDATE_DOWNLOAD_SIZE, RULE_UPDATE_HTTP, RULE_UPDATE_INSTALL, RULE_UPDATE_INVALID_RESPONSE,
    RULE_UPDATE_NETWORK, RULE_UPDATE_SIGNATURE, RULE_UPDATE_TIMEOUT, RULE_UPDATE_UNSUPPORTED,
    RULE_UPDATE_UNSUPPORTED_FORMAT, update_cancelled, update_check_failed, update_download_failed,
    update_install_failed, update_unconfigured, update_unsupported,
};
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Url, Wry};
use tauri_plugin_updater::{Error as PluginError, Update, Updater, UpdaterExt};
use time::format_description::well_known::Rfc3339;
use tokio::sync::watch;
use tracing::{debug, warn};

use crate::update::{
    AvailableUpdate, DownloadProgress, DownloadSummary, UpdateBackend, UpdateFuture, UpdateSupport,
};

/// Maximum accepted length of the compile-time public key.
const MAX_UPDATE_PUBKEY_LEN: usize = 256;
/// Maximum accepted length of a compile-time update endpoint.
const MAX_UPDATE_ENDPOINT_LEN: usize = 2_048;
/// Hard cap for a downloaded update artifact (512 MiB).
const MAX_UPDATE_BYTES: u64 = 512 * 1024 * 1024;
/// Timeout for the release manifest check.
const UPDATE_CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// Connect timeout for the artifact download.
const UPDATE_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Read timeout for the artifact download (no fixed total timeout).
const UPDATE_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Redirect limit shared by the check and artifact requests.
const MAX_UPDATE_REDIRECTS: usize = 5;

/// Which updater operation produced a failure, used to pick the stable code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpdateOperation {
    Check,
    Download,
    Install,
}

/// Diagnostic token for an unusable provisioning value.
///
/// Tokens never include the supplied value because values could be
/// accidentally sensitive local configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfigDiagnostic {
    PubkeyMissing,
    PubkeyInvalid,
    StableEndpointMissing,
    StableEndpointInvalid,
    BetaEndpointMissing,
    BetaEndpointInvalid,
}

impl ConfigDiagnostic {
    const fn token(self) -> &'static str {
        match self {
            Self::PubkeyMissing => "pubkey_missing",
            Self::PubkeyInvalid => "pubkey_invalid",
            Self::StableEndpointMissing => "stable_endpoint_missing",
            Self::StableEndpointInvalid => "stable_endpoint_invalid",
            Self::BetaEndpointMissing => "beta_endpoint_missing",
            Self::BetaEndpointInvalid => "beta_endpoint_invalid",
        }
    }

    const fn is_invalid(self) -> bool {
        matches!(
            self,
            Self::PubkeyInvalid | Self::StableEndpointInvalid | Self::BetaEndpointInvalid
        )
    }
}

/// Validated compile-time updater provisioning.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct UpdaterConfig {
    pubkey: Option<String>,
    stable_endpoint: Option<String>,
    beta_endpoint: Option<String>,
}

impl UpdaterConfig {
    /// Validates raw provisioning values and returns fixed diagnostic tokens
    /// for anything missing or unusable.
    fn parse(
        pubkey: Option<&str>,
        stable_endpoint: Option<&str>,
        beta_endpoint: Option<&str>,
    ) -> (Self, Vec<ConfigDiagnostic>) {
        let mut diagnostics = Vec::new();
        let pubkey = validate_pubkey(pubkey, &mut diagnostics);
        let stable_endpoint = validate_endpoint(stable_endpoint, "stable", &mut diagnostics);
        let beta_endpoint = validate_endpoint(beta_endpoint, "beta", &mut diagnostics);
        (
            Self {
                pubkey,
                stable_endpoint,
                beta_endpoint,
            },
            diagnostics,
        )
    }

    /// Reads provisioning from compile-time environment variables and logs
    /// only fixed diagnostic tokens for unusable values.
    fn from_env() -> Self {
        let (config, diagnostics) = Self::parse(
            option_env!("SWARM_UPDATER_PUBKEY"),
            option_env!("SWARM_UPDATER_STABLE_ENDPOINT"),
            option_env!("SWARM_UPDATER_BETA_ENDPOINT"),
        );
        for diagnostic in diagnostics {
            if diagnostic.is_invalid() {
                warn!(
                    rule = diagnostic.token(),
                    "updater provisioning value is invalid"
                );
            } else {
                debug!(
                    rule = diagnostic.token(),
                    "updater provisioning value is absent"
                );
            }
        }
        config
    }

    fn support(&self) -> UpdateSupport {
        let pubkey_ready = self.pubkey.is_some();
        let endpoint_ready = self.stable_endpoint.is_some() || self.beta_endpoint.is_some();
        if pubkey_ready && endpoint_ready {
            UpdateSupport::Ready
        } else {
            UpdateSupport::Unconfigured
        }
    }

    fn endpoint(&self, channel: UpdateChannel) -> Option<&str> {
        match channel {
            UpdateChannel::Stable => self.stable_endpoint.as_deref(),
            UpdateChannel::Beta => self.beta_endpoint.as_deref(),
        }
    }
}

fn validate_pubkey(raw: Option<&str>, diagnostics: &mut Vec<ConfigDiagnostic>) -> Option<String> {
    let Some(raw) = raw else {
        diagnostics.push(ConfigDiagnostic::PubkeyMissing);
        return None;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        diagnostics.push(ConfigDiagnostic::PubkeyMissing);
        return None;
    }
    if trimmed.len() > MAX_UPDATE_PUBKEY_LEN || !trimmed.bytes().all(|byte| byte.is_ascii_graphic())
    {
        diagnostics.push(ConfigDiagnostic::PubkeyInvalid);
        return None;
    }
    Some(trimmed.to_owned())
}

fn validate_endpoint(
    raw: Option<&str>,
    channel: &'static str,
    diagnostics: &mut Vec<ConfigDiagnostic>,
) -> Option<String> {
    let Some(raw) = raw else {
        diagnostics.push(if channel == "stable" {
            ConfigDiagnostic::StableEndpointMissing
        } else {
            ConfigDiagnostic::BetaEndpointMissing
        });
        return None;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        diagnostics.push(if channel == "stable" {
            ConfigDiagnostic::StableEndpointMissing
        } else {
            ConfigDiagnostic::BetaEndpointMissing
        });
        return None;
    }
    let invalid = || {
        if channel == "stable" {
            ConfigDiagnostic::StableEndpointInvalid
        } else {
            ConfigDiagnostic::BetaEndpointInvalid
        }
    };
    if trimmed.len() > MAX_UPDATE_ENDPOINT_LEN
        || trimmed
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        diagnostics.push(invalid());
        return None;
    }
    let Ok(url) = Url::parse(trimmed) else {
        diagnostics.push(invalid());
        return None;
    };
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        diagnostics.push(invalid());
        return None;
    }
    Some(trimmed.to_owned())
}

/// Network policy derived from persisted [`NetworkSettings`].
#[derive(Clone)]
struct NetworkPolicy {
    proxy_url: Option<Url>,
    proxy: Option<reqwest::Proxy>,
    interface: Option<String>,
}

impl NetworkPolicy {
    fn from_settings(
        network: &NetworkSettings,
        operation: UpdateOperation,
    ) -> Result<Self, AppError> {
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        if network.bind_device_name.is_some() {
            return Err(update_unsupported(RULE_UPDATE_INTERFACE_UNSUPPORTED));
        }
        let interface = network.bind_device_name.clone();
        let (proxy_url, proxy) = match network.proxy_url.as_deref() {
            Some(raw) => {
                let url =
                    Url::parse(raw).map_err(|_| operation_error(operation, RULE_UPDATE_NETWORK))?;
                let proxy = reqwest::Proxy::all(url.clone())
                    .map_err(|_| operation_error(operation, RULE_UPDATE_NETWORK))?;
                (Some(url), Some(proxy))
            }
            None => (None, None),
        };
        Ok(Self {
            proxy_url,
            proxy,
            interface,
        })
    }

    fn interface(&self) -> Option<&str> {
        self.interface.as_deref()
    }

    fn apply_proxy(&self, builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
        match self.proxy.as_ref() {
            Some(proxy) => builder.proxy(proxy.clone()),
            None => builder.no_proxy(),
        }
    }
}

/// Applies HTTPS-only transport, redirect limits, timeouts, and optional Unix
/// interface binding. Proxy configuration is applied separately because the
/// plugin applies its own proxy/no-proxy before calling the client hook.
fn apply_transport(
    interface: Option<&str>,
    mut builder: reqwest::ClientBuilder,
) -> reqwest::ClientBuilder {
    builder = builder
        .https_only(true)
        .redirect(reqwest::redirect::Policy::limited(MAX_UPDATE_REDIRECTS))
        .connect_timeout(UPDATE_CONNECT_TIMEOUT)
        .read_timeout(UPDATE_READ_TIMEOUT);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if let Some(interface) = interface {
        builder = builder.interface(interface);
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let _ = interface;
    builder
}

/// Pending release metadata captured by a successful check.
struct PendingUpdate {
    update: Update,
    network: NetworkSettings,
}

/// Desktop backend that verifies and installs updates through the plugin.
struct DesktopUpdater {
    app: AppHandle<Wry>,
    config: UpdaterConfig,
    pending: Mutex<Option<PendingUpdate>>,
    downloaded: Mutex<Option<Vec<u8>>>,
}

impl DesktopUpdater {
    fn new(app: AppHandle<Wry>, config: UpdaterConfig) -> Self {
        Self {
            app,
            config,
            pending: Mutex::new(None),
            downloaded: Mutex::new(None),
        }
    }

    fn pending_snapshot(&self) -> Option<(Update, NetworkSettings)> {
        let pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        pending
            .as_ref()
            .map(|entry| (entry.update.clone(), entry.network.clone()))
    }

    fn store_pending(&self, update: Update, network: NetworkSettings) {
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(PendingUpdate { update, network });
    }

    fn set_downloaded(&self, bytes: Option<Vec<u8>>) {
        *self
            .downloaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = bytes;
    }

    fn take_download(&self) -> Option<(Update, Vec<u8>)> {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        let mut downloaded = self
            .downloaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let (Some(entry), Some(bytes)) = (pending.take(), downloaded.take()) {
            Some((entry.update, bytes))
        } else {
            *pending = None;
            *downloaded = None;
            None
        }
    }

    fn clear_state(&self) {
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = None;
        *self
            .downloaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn build_updater(
        &self,
        endpoint: &str,
        network: &NetworkSettings,
    ) -> Result<Updater, AppError> {
        let Some(pubkey) = self.config.pubkey.as_deref() else {
            return Err(update_unconfigured());
        };
        let endpoint_url = Url::parse(endpoint).map_err(|_| update_unconfigured())?;
        let policy = NetworkPolicy::from_settings(network, UpdateOperation::Check)?;
        let mut builder = self
            .app
            .updater_builder()
            .pubkey(pubkey)
            .timeout(UPDATE_CHECK_TIMEOUT);
        builder = match policy.proxy_url.clone() {
            Some(proxy_url) => builder.proxy(proxy_url),
            None => builder.no_proxy(),
        };
        let interface = policy.interface().map(str::to_owned);
        builder =
            builder.configure_client(move |client| apply_transport(interface.as_deref(), client));
        let builder = builder
            .endpoints(vec![endpoint_url])
            .map_err(|error| map_plugin_error(error, UpdateOperation::Check))?;
        builder
            .build()
            .map_err(|error| map_plugin_error(error, UpdateOperation::Check))
    }
}

impl UpdateBackend for DesktopUpdater {
    fn support(&self) -> UpdateSupport {
        self.config.support()
    }

    fn current_version(&self) -> String {
        self.app.package_info().version.to_string()
    }

    fn check<'a>(
        &'a self,
        channel: UpdateChannel,
        network: &'a NetworkSettings,
        cancel: watch::Receiver<bool>,
    ) -> UpdateFuture<'a, Option<AvailableUpdate>> {
        Box::pin(async move {
            self.clear_state();
            if self.config.support() != UpdateSupport::Ready {
                return Err(update_unconfigured());
            }
            let Some(endpoint) = self.config.endpoint(channel) else {
                return Err(update_unconfigured());
            };
            let updater = self.build_updater(endpoint, network)?;
            let mut cancel = cancel;
            let outcome = tokio::select! {
                biased;
                _ = cancel.changed() => return Err(update_cancelled()),
                result = updater.check() => result,
            };
            match outcome {
                Ok(None) => {
                    self.clear_state();
                    Ok(None)
                }
                Ok(Some(update)) => {
                    let available = AvailableUpdate {
                        version: update.version.clone(),
                        release_notes: update.body.clone(),
                        release_date: update.date.and_then(|date| date.format(&Rfc3339).ok()),
                    };
                    self.store_pending(update, network.clone());
                    Ok(Some(available))
                }
                Err(error) => {
                    self.clear_state();
                    Err(map_plugin_error(error, UpdateOperation::Check))
                }
            }
        })
    }

    fn download(
        &self,
        progress: DownloadProgress,
        cancel: watch::Receiver<bool>,
    ) -> UpdateFuture<'_, DownloadSummary> {
        Box::pin(async move {
            let Some((update, network)) = self.pending_snapshot() else {
                return Err(update_download_failed(RULE_UPDATE_INVALID_RESPONSE));
            };
            let policy = NetworkPolicy::from_settings(&network, UpdateOperation::Download)?;
            let url = update.download_url.clone();
            if url.scheme() != "https"
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(update_download_failed(RULE_UPDATE_INVALID_RESPONSE));
            }
            self.set_downloaded(None);
            // The plugin's check path installs the rustls ring provider before
            // the first request, and downloads only follow a successful check.
            let user_agent = format!("Swarm/{}", self.current_version());
            let client = policy
                .apply_proxy(apply_transport(
                    policy.interface(),
                    reqwest::Client::builder().user_agent(user_agent),
                ))
                .build()
                .map_err(|error| map_reqwest_error(&error))?;
            let mut cancel = cancel;
            let response = tokio::select! {
                biased;
                _ = cancel.changed() => return Err(update_cancelled()),
                result = client
                    .get(url)
                    .header(ACCEPT, "application/octet-stream")
                    .send() => result,
            };
            let mut response = response.map_err(|error| map_reqwest_error(&error))?;
            if !response.status().is_success() {
                return Err(update_download_failed(RULE_UPDATE_HTTP));
            }
            let declared = response.content_length();
            if declared.is_some_and(|total| total > MAX_UPDATE_BYTES) {
                return Err(update_download_failed(RULE_UPDATE_DOWNLOAD_SIZE));
            }
            let mut total = declared;
            progress.report(0, total);
            let mut bytes: Vec<u8> = Vec::new();
            let mut downloaded: u64 = 0;
            loop {
                let next = tokio::select! {
                    biased;
                    _ = cancel.changed() => return Err(update_cancelled()),
                    result = response.chunk() => result,
                };
                match next {
                    Ok(Some(chunk)) => {
                        let chunk_len = u64::try_from(chunk.len())
                            .map_err(|_| update_download_failed(RULE_UPDATE_DOWNLOAD_SIZE))?;
                        downloaded = downloaded
                            .checked_add(chunk_len)
                            .ok_or_else(|| update_download_failed(RULE_UPDATE_DOWNLOAD_SIZE))?;
                        if downloaded > MAX_UPDATE_BYTES {
                            return Err(update_download_failed(RULE_UPDATE_DOWNLOAD_SIZE));
                        }
                        if total.is_none_or(|declared_total| downloaded > declared_total) {
                            total = Some(downloaded);
                        }
                        bytes
                            .try_reserve(chunk.len())
                            .map_err(|_| update_download_failed(RULE_UPDATE_DOWNLOAD_SIZE))?;
                        bytes.extend_from_slice(&chunk);
                        progress.report(downloaded, total);
                    }
                    Ok(None) => break,
                    Err(error) => return Err(map_reqwest_error(&error)),
                }
            }
            let verify_update = update.clone();
            let verified = tokio::task::spawn_blocking(move || {
                let result = verify_update.verify(&bytes);
                (bytes, result)
            })
            .await;
            let (bytes, verification) =
                verified.map_err(|_| update_download_failed(RULE_UPDATE_SIGNATURE))?;
            if verification.is_err() {
                return Err(update_download_failed(RULE_UPDATE_SIGNATURE));
            }
            self.set_downloaded(Some(bytes));
            Ok(DownloadSummary {
                downloaded_bytes: downloaded,
                total_bytes: total,
            })
        })
    }

    fn install(&self) -> UpdateFuture<'_, ()> {
        Box::pin(async move {
            let Some((update, bytes)) = self.take_download() else {
                return Err(update_install_failed(RULE_UPDATE_INSTALL));
            };
            let outcome = tokio::task::spawn_blocking(move || update.install(&bytes))
                .await
                .map_err(|_| update_install_failed(RULE_UPDATE_INSTALL))
                .and_then(|result| {
                    result.map_err(|error| map_plugin_error(error, UpdateOperation::Install))
                });
            match outcome {
                Ok(()) => {
                    // Windows exits inside the plugin after launching the
                    // installer; other desktop platforms restart explicitly.
                    #[cfg(not(target_os = "windows"))]
                    self.app.request_restart();
                    Ok(())
                }
                Err(error) => {
                    self.clear_state();
                    Err(error)
                }
            }
        })
    }

    fn clear(&self) {
        self.clear_state();
    }
}

/// Builds the desktop update backend with compile-time provisioning.
pub(crate) fn desktop_backend(app: &AppHandle<Wry>) -> Arc<dyn UpdateBackend> {
    Arc::new(DesktopUpdater::new(app.clone(), UpdaterConfig::from_env()))
}

/// Registers the updater plugin desktop-only.
///
/// The plugin's JavaScript commands stay unreachable because the capability
/// only grants `core:default`; Swarm uses the Rust plugin API exclusively.
pub(crate) fn plugin() -> TauriPlugin<Wry, tauri_plugin_updater::Config> {
    tauri_plugin_updater::Builder::new().build::<Wry>()
}

fn operation_error(operation: UpdateOperation, rule: &'static str) -> AppError {
    match operation {
        UpdateOperation::Check => update_check_failed(rule),
        UpdateOperation::Download => update_download_failed(rule),
        UpdateOperation::Install => update_install_failed(rule),
    }
}

fn fallback_error(operation: UpdateOperation) -> AppError {
    match operation {
        UpdateOperation::Check => update_check_failed(RULE_UPDATE_NETWORK),
        UpdateOperation::Download => update_download_failed(RULE_UPDATE_NETWORK),
        UpdateOperation::Install => update_install_failed(RULE_UPDATE_INSTALL),
    }
}

fn map_plugin_error(error: PluginError, operation: UpdateOperation) -> AppError {
    match error {
        PluginError::EmptyEndpoints | PluginError::InsecureTransportProtocol => {
            update_unconfigured()
        }
        PluginError::UnsupportedArch | PluginError::UnsupportedOs => {
            update_unsupported(RULE_UPDATE_UNSUPPORTED)
        }
        PluginError::Reqwest(error) => operation_error(
            operation,
            if error.is_timeout() {
                RULE_UPDATE_TIMEOUT
            } else {
                RULE_UPDATE_NETWORK
            },
        ),
        PluginError::ReleaseNotFound
        | PluginError::Serialization(_)
        | PluginError::Semver(_)
        | PluginError::UrlParse(_)
        | PluginError::FormatDate
        | PluginError::TargetNotFound(_)
        | PluginError::TargetsNotFound(_) => {
            operation_error(operation, RULE_UPDATE_INVALID_RESPONSE)
        }
        PluginError::Minisign(_)
        | PluginError::Base64(_)
        | PluginError::SignatureUtf8(_)
        | PluginError::SignedVersionMismatch { .. }
        | PluginError::MissingSignedVersion => operation_error(operation, RULE_UPDATE_SIGNATURE),
        PluginError::InvalidUpdaterFormat | PluginError::BinaryNotFoundInArchive => {
            operation_error(operation, RULE_UPDATE_UNSUPPORTED_FORMAT)
        }
        PluginError::FailedToDetermineExtractPath
        | PluginError::TempDirNotOnSameMountPoint
        | PluginError::PreviousAppNotRestored(_)
        | PluginError::TempDirNotFound
        | PluginError::AuthenticationFailed
        | PluginError::DebInstallFailed
        | PluginError::PackageInstallFailed
        | PluginError::Tauri(_)
        | PluginError::Io(_) => operation_error(operation, RULE_UPDATE_INSTALL),
        PluginError::Network(_)
        | PluginError::Http(_)
        | PluginError::InvalidHeaderValue(_)
        | PluginError::InvalidHeaderName(_) => operation_error(operation, RULE_UPDATE_NETWORK),
        _ => fallback_error(operation),
    }
}

fn classify_reqwest_failure(is_timeout: bool, is_redirect: bool, is_builder: bool) -> &'static str {
    if is_timeout {
        RULE_UPDATE_TIMEOUT
    } else if is_redirect || is_builder {
        RULE_UPDATE_INVALID_RESPONSE
    } else {
        RULE_UPDATE_NETWORK
    }
}

fn map_reqwest_error(error: &reqwest::Error) -> AppError {
    update_download_failed(classify_reqwest_failure(
        error.is_timeout(),
        error.is_redirect(),
        error.is_builder(),
    ))
}

#[cfg(test)]
mod tests {
    use swarm_ipc::update::RULE_UPDATE_UNCONFIGURED;

    use super::*;

    const PUBKEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    const STABLE: &str = "https://releases.example.test/stable/latest.json";
    const BETA: &str = "https://releases.example.test/beta/latest.json";

    fn rule(error: &AppError) -> Option<&str> {
        error.details.get("rule").map(String::as_str)
    }

    #[test]
    fn parse_reports_missing_values_and_fails_closed() {
        let (config, diagnostics) = UpdaterConfig::parse(None, None, None);
        assert_eq!(config.pubkey, None);
        assert_eq!(config.stable_endpoint, None);
        assert_eq!(config.beta_endpoint, None);
        assert_eq!(config.support(), UpdateSupport::Unconfigured);
        assert_eq!(
            diagnostics,
            vec![
                ConfigDiagnostic::PubkeyMissing,
                ConfigDiagnostic::StableEndpointMissing,
                ConfigDiagnostic::BetaEndpointMissing,
            ]
        );
    }

    #[test]
    fn parse_accepts_valid_provisioning_per_channel_without_fallback() {
        let (config, diagnostics) = UpdaterConfig::parse(Some(PUBKEY), Some(STABLE), None);
        assert_eq!(diagnostics, vec![ConfigDiagnostic::BetaEndpointMissing]);
        assert_eq!(config.support(), UpdateSupport::Ready);
        assert_eq!(config.endpoint(UpdateChannel::Stable), Some(STABLE));
        assert_eq!(config.endpoint(UpdateChannel::Beta), None);

        let (beta_only, diagnostics) = UpdaterConfig::parse(Some(PUBKEY), None, Some(BETA));
        assert_eq!(diagnostics, vec![ConfigDiagnostic::StableEndpointMissing]);
        assert_eq!(beta_only.support(), UpdateSupport::Ready);
        assert_eq!(beta_only.endpoint(UpdateChannel::Stable), None);
        assert_eq!(beta_only.endpoint(UpdateChannel::Beta), Some(BETA));
    }

    #[test]
    fn parse_trims_and_rejects_malformed_pubkeys() {
        let (config, diagnostics) = UpdaterConfig::parse(
            Some(&format!("  {PUBKEY}  ")),
            Some(&format!("  {STABLE} ")),
            Some(&format!("\t{BETA}\n")),
        );
        assert_eq!(diagnostics, Vec::<ConfigDiagnostic>::new());
        assert_eq!(config.pubkey.as_deref(), Some(PUBKEY));
        assert_eq!(config.stable_endpoint.as_deref(), Some(STABLE));
        assert_eq!(config.beta_endpoint.as_deref(), Some(BETA));

        for invalid in [
            "has space inside".to_owned(),
            "non\u{00e9}ascii".to_owned(),
            "line\nbreak".to_owned(),
            "a".repeat(MAX_UPDATE_PUBKEY_LEN + 1),
        ] {
            let (_, diagnostics) = UpdaterConfig::parse(Some(&invalid), None, None);
            assert_eq!(
                diagnostics.first(),
                Some(&ConfigDiagnostic::PubkeyInvalid),
                "expected invalid pubkey token for {invalid:?}"
            );
            assert_eq!(
                diagnostics.first().map(|value| value.token()),
                Some("pubkey_invalid")
            );
        }
        let (trimmed_empty, diagnostics) = UpdaterConfig::parse(Some("   "), None, None);
        assert_eq!(trimmed_empty.pubkey, None);
        assert_eq!(diagnostics.first(), Some(&ConfigDiagnostic::PubkeyMissing));
    }

    #[test]
    fn parse_rejects_unsafe_or_malformed_endpoints() {
        let invalid = [
            "https://".to_owned(),
            "relative/path.json".to_owned(),
            "http://releases.example.test/latest.json".to_owned(),
            "https://user:pass@releases.example.test/latest.json".to_owned(),
            "https://user@releases.example.test/latest.json".to_owned(),
            "https://releases.example.test/latest.json#fragment".to_owned(),
            "https://releases.example.test/la test.json".to_owned(),
            "https://releases.example.test/la\nst.json".to_owned(),
            format!(
                "https://releases.example.test/{}",
                "a".repeat(MAX_UPDATE_ENDPOINT_LEN)
            ),
        ];
        for endpoint in invalid {
            let (config, diagnostics) = UpdaterConfig::parse(None, Some(&endpoint), None);
            assert_eq!(config.stable_endpoint, None, "endpoint {endpoint:?}");
            assert!(
                diagnostics.contains(&ConfigDiagnostic::StableEndpointInvalid),
                "expected invalid endpoint token for {endpoint:?}: {diagnostics:?}"
            );
        }
        let (_, diagnostics) = UpdaterConfig::parse(None, Some("  "), None);
        assert!(
            diagnostics.contains(&ConfigDiagnostic::StableEndpointMissing),
            "whitespace endpoint is reported as missing: {diagnostics:?}"
        );
    }

    #[test]
    fn parse_accepts_bounded_endpoint_with_path_and_query() {
        let endpoint = "https://releases.example.test/swarm/stable.json?channel=stable";
        let (config, diagnostics) = UpdaterConfig::parse(Some(PUBKEY), Some(endpoint), None);
        assert_eq!(diagnostics, vec![ConfigDiagnostic::BetaEndpointMissing]);
        assert_eq!(config.stable_endpoint.as_deref(), Some(endpoint));
    }

    #[test]
    fn parse_requires_both_pubkey_and_an_endpoint_for_ready() {
        let (no_pubkey, _) = UpdaterConfig::parse(Some(" "), Some(STABLE), Some(BETA));
        assert_eq!(no_pubkey.support(), UpdateSupport::Unconfigured);

        let (no_endpoint, _) = UpdaterConfig::parse(Some(PUBKEY), None, None);
        assert_eq!(no_endpoint.support(), UpdateSupport::Unconfigured);
    }

    #[test]
    fn plugin_errors_map_to_stable_codes_and_rule_tokens() {
        let unconfigured = map_plugin_error(PluginError::EmptyEndpoints, UpdateOperation::Check);
        assert_eq!(unconfigured.code, "update_unconfigured");
        assert_eq!(rule(&unconfigured), Some(RULE_UPDATE_UNCONFIGURED));
        let insecure = map_plugin_error(
            PluginError::InsecureTransportProtocol,
            UpdateOperation::Check,
        );
        assert_eq!(insecure.code, "update_unconfigured");

        let unsupported = map_plugin_error(PluginError::UnsupportedArch, UpdateOperation::Check);
        assert_eq!(unsupported.code, "update_unsupported");
        assert_eq!(rule(&unsupported), Some(RULE_UPDATE_UNSUPPORTED));

        assert_eq!(
            rule(&map_plugin_error(
                PluginError::ReleaseNotFound,
                UpdateOperation::Check
            )),
            Some(RULE_UPDATE_INVALID_RESPONSE)
        );
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::TargetNotFound("windows-x86_64".into()),
                UpdateOperation::Check
            )),
            Some(RULE_UPDATE_INVALID_RESPONSE)
        );
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::FormatDate,
                UpdateOperation::Check
            )),
            Some(RULE_UPDATE_INVALID_RESPONSE)
        );
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::SignatureUtf8("sig".into()),
                UpdateOperation::Download
            )),
            Some(RULE_UPDATE_SIGNATURE)
        );
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::MissingSignedVersion,
                UpdateOperation::Install
            )),
            Some(RULE_UPDATE_SIGNATURE)
        );
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::SignedVersionMismatch {
                    signed: "1.0.0".into(),
                    announced: "2.0.0".into(),
                },
                UpdateOperation::Install
            )),
            Some(RULE_UPDATE_SIGNATURE)
        );
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::InvalidUpdaterFormat,
                UpdateOperation::Install
            )),
            Some(RULE_UPDATE_UNSUPPORTED_FORMAT)
        );
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::BinaryNotFoundInArchive,
                UpdateOperation::Install
            )),
            Some(RULE_UPDATE_UNSUPPORTED_FORMAT)
        );
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::Network("raw".into()),
                UpdateOperation::Check
            )),
            Some(RULE_UPDATE_NETWORK)
        );
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::TempDirNotFound,
                UpdateOperation::Install
            )),
            Some(RULE_UPDATE_INSTALL)
        );
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::AuthenticationFailed,
                UpdateOperation::Install
            )),
            Some(RULE_UPDATE_INSTALL)
        );
        let install_error =
            map_plugin_error(PluginError::PackageInstallFailed, UpdateOperation::Install);
        assert_eq!(install_error.code, "update_install_failed");
        assert_eq!(rule(&install_error), Some(RULE_UPDATE_INSTALL));
    }

    #[test]
    fn plugin_http_header_and_io_errors_map_by_category() {
        let bad_uri = tauri::http::Request::builder()
            .uri("http://[::1")
            .body(())
            .expect_err("invalid URI");
        let http_error = PluginError::Http(bad_uri);
        assert_eq!(
            rule(&map_plugin_error(http_error, UpdateOperation::Check)),
            Some(RULE_UPDATE_NETWORK)
        );
        let bad_header =
            tauri::http::header::HeaderValue::from_str("\n").expect_err("invalid header value");
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::InvalidHeaderValue(bad_header),
                UpdateOperation::Check
            )),
            Some(RULE_UPDATE_NETWORK)
        );
        let bad_name =
            tauri::http::header::HeaderName::from_bytes(b"\n").expect_err("invalid header name");
        assert_eq!(
            rule(&map_plugin_error(
                PluginError::InvalidHeaderName(bad_name),
                UpdateOperation::Download
            )),
            Some(RULE_UPDATE_NETWORK)
        );
        let io_error = PluginError::Io(std::io::Error::other("raw io text"));
        let mapped = map_plugin_error(io_error, UpdateOperation::Install);
        assert_eq!(mapped.code, "update_install_failed");
        assert_eq!(rule(&mapped), Some(RULE_UPDATE_INSTALL));
    }

    #[test]
    fn fallback_and_reqwest_classification_are_stable() {
        assert_eq!(
            rule(&fallback_error(UpdateOperation::Check)),
            Some(RULE_UPDATE_NETWORK)
        );
        assert_eq!(
            fallback_error(UpdateOperation::Check).code,
            "update_check_failed"
        );
        assert_eq!(
            rule(&fallback_error(UpdateOperation::Download)),
            Some(RULE_UPDATE_NETWORK)
        );
        assert_eq!(
            fallback_error(UpdateOperation::Download).code,
            "update_download_failed"
        );
        assert_eq!(
            rule(&fallback_error(UpdateOperation::Install)),
            Some(RULE_UPDATE_INSTALL)
        );
        assert_eq!(
            fallback_error(UpdateOperation::Install).code,
            "update_install_failed"
        );

        assert_eq!(
            classify_reqwest_failure(true, false, false),
            RULE_UPDATE_TIMEOUT
        );
        assert_eq!(
            classify_reqwest_failure(false, true, false),
            RULE_UPDATE_INVALID_RESPONSE
        );
        assert_eq!(
            classify_reqwest_failure(false, false, true),
            RULE_UPDATE_INVALID_RESPONSE
        );
        assert_eq!(
            classify_reqwest_failure(false, false, false),
            RULE_UPDATE_NETWORK
        );
    }

    #[test]
    fn network_policy_rejects_invalid_proxy_and_windows_interface() {
        let invalid_proxy = NetworkSettings {
            proxy_url: Some("not a proxy".into()),
            ..NetworkSettings::default()
        };
        let Err(error) = NetworkPolicy::from_settings(&invalid_proxy, UpdateOperation::Check)
        else {
            panic!("invalid proxy must fail");
        };
        assert_eq!(error.code, "update_check_failed");
        assert_eq!(rule(&error), Some(RULE_UPDATE_NETWORK));

        let proxied = NetworkSettings {
            proxy_url: Some("socks5://127.0.0.1:1080".into()),
            ..NetworkSettings::default()
        };
        let policy = NetworkPolicy::from_settings(&proxied, UpdateOperation::Check)
            .expect("valid socks proxy");
        assert!(policy.proxy.is_some());
        assert_eq!(
            policy.proxy_url.as_ref().map(Url::as_str),
            Some("socks5://127.0.0.1:1080")
        );

        let interface = NetworkSettings {
            bind_device_name: Some("eth0".into()),
            ..NetworkSettings::default()
        };
        let result = NetworkPolicy::from_settings(&interface, UpdateOperation::Check);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let policy = result.expect("unix interface binding is supported");
            assert_eq!(policy.interface.as_deref(), Some("eth0"));
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let Err(error) = result else {
                panic!("windows interface binding must fail closed");
            };
            assert_eq!(error.code, "update_unsupported");
            assert_eq!(rule(&error), Some(RULE_UPDATE_INTERFACE_UNSUPPORTED));
        }
    }
}
