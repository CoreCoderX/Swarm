//! Android mobile shell controller: transfer conditions, foreground-service
//! reconciliation, notification actions, and runtime permission requests.
//!
//! The transfer policy itself lives in `swarm-core`; this module only observes
//! platform facts through [`MobilePlatform`], feeds them to [`MobileCore`], and
//! keeps the Android foreground service notification in sync with the core's
//! transfer work. Tauri plugin types stay behind the seams so the planner and
//! controller actor are deterministic and testable with fakes.

// Compiled on every target so the planner and actor tests run in host CI; only
// Android constructs the controller in production.
#![cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use swarm_core::{
    Core, CoreError, LOW_STORAGE_THRESHOLD_BYTES, MobileConditions, TransferBlocker, TransferWork,
};
use swarm_domain::AppError;
use swarm_ipc::mobile::{
    DynamicColorDto, DynamicColorSchemeDto, MobileBatteryDto, MobileForegroundDto,
    MobileNetworkDto, MobilePermissionDto, MobilePermissionStateDto, MobilePermissionsDto,
    MobileStatusDto, MobileStorageDto, MobileTransportDto, RULE_MOBILE_CONTROLLER,
    RULE_MOBILE_NOT_ANDROID, RULE_MOBILE_PERMISSION_BUSY, RULE_MOBILE_PERMISSION_REJECTED,
    RULE_MOBILE_PLATFORM, SafeAreaInsetsDto, blocker_to_dto, mobile_permission_failed,
    mobile_unavailable, mobile_unsupported,
};
use tauri::Runtime;
use tauri_plugin_platform_android::{
    BatteryStatus, DynamicColor, DynamicColorScheme, ExternalIntent, ForegroundRequest,
    NetworkStatus, NetworkTransport, PermissionState, PermissionStates, Platform, PlatformError,
    SafeAreaInsets, ServiceState, StorageInfo,
};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tracing::{debug, warn};

/// Capacity of the bounded controller command queue (await backpressure).
const COMMAND_CAPACITY: usize = 32;
/// Capacity of the bounded permission-completion queue.
const PERMISSION_COMPLETION_CAPACITY: usize = 4;
/// Background reconcile interval.
const TICK_INTERVAL: Duration = Duration::from_millis(1000);
/// Conditions are refreshed every N ticks (2 s).
const CONDITIONS_TICK_INTERVAL: u64 = 2;
/// Permissions are refreshed every N ticks (5 s).
const PERMISSION_TICK_INTERVAL: u64 = 5;
/// A foreground start that neither succeeds nor reports an error within this
/// window is treated as failed so the controller does not wait forever.
const PENDING_START_TIMEOUT_MS: u64 = 10_000;
/// Minimum spacing between speed-only notification updates.
const NOTIFICATION_SPEED_INTERVAL_MS: u64 = 5_000;
/// Grace period for enqueueing the shutdown command.
const SHUTDOWN_SEND_TIMEOUT: Duration = Duration::from_millis(250);
/// Grace period for the actor to acknowledge shutdown before it is aborted.
const SHUTDOWN_REPLY_TIMEOUT: Duration = Duration::from_millis(250);

/// Boxed future returned by [`MobilePlatform`] operations.
type PlatformFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PlatformError>> + Send + 'a>>;
/// Boxed future returned by [`MobileCore`] operations.
type CoreFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, CoreError>> + Send + 'a>>;

/// Platform capabilities the mobile controller observes and drives.
pub(crate) trait MobilePlatform: Send + Sync {
    /// Active network transport and metering facts.
    fn network_status(&self) -> PlatformFuture<'_, NetworkStatus>;
    /// Battery level, charging, and battery-saver facts.
    fn battery_status(&self) -> PlatformFuture<'_, BatteryStatus>;
    /// App storage roots and free-space facts.
    fn storage_info(&self) -> PlatformFuture<'_, StorageInfo>;
    /// Current runtime permission states.
    fn permission_states(&self) -> PlatformFuture<'_, PermissionStates>;
    /// Shows the system permission prompt for `alias`.
    fn request_permissions(&self, alias: &'static str) -> PlatformFuture<'_, PermissionStates>;
    /// Reads the foreground service and notification action snapshot.
    fn service_state(&self) -> PlatformFuture<'_, ServiceState>;
    /// Starts the foreground service and its notification.
    fn start_foreground(&self, request: ForegroundRequest) -> PlatformFuture<'_, ServiceState>;
    /// Updates the notification content and action.
    fn update_foreground(&self, request: ForegroundRequest) -> PlatformFuture<'_, ServiceState>;
    /// Stops the foreground service and removes its notification.
    fn stop_foreground(&self) -> PlatformFuture<'_, ServiceState>;
    /// System bar and display cutout insets in CSS pixels.
    fn safe_area_insets(&self) -> PlatformFuture<'_, SafeAreaInsets>;
    /// Android system dynamic-color roles for the light and dark schemes.
    fn dynamic_color(&self) -> PlatformFuture<'_, DynamicColor>;
    /// Drains external sources delivered through Android intents.
    fn take_external_intents(&self) -> PlatformFuture<'_, Vec<ExternalIntent>>;
}

impl<R: Runtime> MobilePlatform for Platform<R> {
    fn network_status(&self) -> PlatformFuture<'_, NetworkStatus> {
        Box::pin(async move { Platform::network_status(self).await })
    }

    fn battery_status(&self) -> PlatformFuture<'_, BatteryStatus> {
        Box::pin(async move { Platform::battery_status(self).await })
    }

    fn storage_info(&self) -> PlatformFuture<'_, StorageInfo> {
        Box::pin(async move { Platform::storage_info(self).await })
    }

    fn permission_states(&self) -> PlatformFuture<'_, PermissionStates> {
        Box::pin(async move { Platform::permission_states(self).await })
    }

    fn request_permissions(&self, alias: &'static str) -> PlatformFuture<'_, PermissionStates> {
        Box::pin(async move {
            let permissions = [alias];
            Platform::request_permissions(self, &permissions).await
        })
    }

    fn service_state(&self) -> PlatformFuture<'_, ServiceState> {
        Box::pin(async move { Platform::service_state(self).await })
    }

    fn start_foreground(&self, request: ForegroundRequest) -> PlatformFuture<'_, ServiceState> {
        Box::pin(async move { Platform::start_foreground(self, &request).await })
    }

    fn update_foreground(&self, request: ForegroundRequest) -> PlatformFuture<'_, ServiceState> {
        Box::pin(async move { Platform::update_foreground(self, &request).await })
    }

    fn stop_foreground(&self) -> PlatformFuture<'_, ServiceState> {
        Box::pin(async move { Platform::stop_foreground(self).await })
    }

    fn safe_area_insets(&self) -> PlatformFuture<'_, SafeAreaInsets> {
        Box::pin(async move { Platform::safe_area_insets(self).await })
    }

    fn dynamic_color(&self) -> PlatformFuture<'_, DynamicColor> {
        Box::pin(async move { Platform::dynamic_color(self).await })
    }

    fn take_external_intents(&self) -> PlatformFuture<'_, Vec<ExternalIntent>> {
        Box::pin(async move { Platform::take_external_intents(self).await })
    }
}

/// Converts validated platform insets into their wire DTO.
#[must_use]
fn safe_area_insets_to_dto(insets: SafeAreaInsets) -> SafeAreaInsetsDto {
    let insets = insets.sanitized();
    SafeAreaInsetsDto {
        top: insets.top,
        right: insets.right,
        bottom: insets.bottom,
        left: insets.left,
    }
}

/// Converts a validated platform color scheme into its wire DTO.
#[must_use]
fn dynamic_color_scheme_to_dto(scheme: DynamicColorScheme) -> DynamicColorSchemeDto {
    DynamicColorSchemeDto {
        primary: scheme.primary,
        on_primary: scheme.on_primary,
        primary_container: scheme.primary_container,
        on_primary_container: scheme.on_primary_container,
        secondary: scheme.secondary,
        on_secondary: scheme.on_secondary,
        secondary_container: scheme.secondary_container,
        on_secondary_container: scheme.on_secondary_container,
        tertiary: scheme.tertiary,
        on_tertiary: scheme.on_tertiary,
        tertiary_container: scheme.tertiary_container,
        on_tertiary_container: scheme.on_tertiary_container,
        error: scheme.error,
        on_error: scheme.on_error,
        error_container: scheme.error_container,
        on_error_container: scheme.on_error_container,
        background: scheme.background,
        on_background: scheme.on_background,
        surface: scheme.surface,
        on_surface: scheme.on_surface,
        surface_variant: scheme.surface_variant,
        on_surface_variant: scheme.on_surface_variant,
        surface_dim: scheme.surface_dim,
        surface_bright: scheme.surface_bright,
        surface_container_lowest: scheme.surface_container_lowest,
        surface_container_low: scheme.surface_container_low,
        surface_container: scheme.surface_container,
        surface_container_high: scheme.surface_container_high,
        surface_container_highest: scheme.surface_container_highest,
        outline: scheme.outline,
        outline_variant: scheme.outline_variant,
        inverse_surface: scheme.inverse_surface,
        inverse_on_surface: scheme.inverse_on_surface,
        inverse_primary: scheme.inverse_primary,
        shadow: scheme.shadow,
        scrim: scheme.scrim,
        surface_tint: scheme.surface_tint,
    }
}

/// Converts platform dynamic-color roles into their wire DTO, failing closed
/// to an unavailable payload when either scheme is missing or malformed.
#[must_use]
fn dynamic_color_to_dto(color: DynamicColor) -> DynamicColorDto {
    let color = color.sanitized();
    if !color.available {
        return DynamicColorDto::default();
    }
    match (color.light, color.dark) {
        (Some(light), Some(dark)) => DynamicColorDto {
            available: true,
            light: Some(dynamic_color_scheme_to_dto(light)),
            dark: Some(dynamic_color_scheme_to_dto(dark)),
        },
        _ => DynamicColorDto::default(),
    }
}

/// Core capabilities used by the mobile controller.
pub(crate) trait MobileCore: Send + Sync {
    /// Reports current platform facts to the transfer gate.
    fn set_transfer_conditions(
        &self,
        conditions: MobileConditions,
    ) -> CoreFuture<'_, Vec<TransferBlocker>>;
    /// Reads current transfer blockers for the persisted mobile settings.
    fn transfer_blockers(&self) -> CoreFuture<'_, Vec<TransferBlocker>>;
    /// Reads aggregate transfer work.
    fn transfer_work(&self) -> CoreFuture<'_, TransferWork>;
    /// Pauses all torrents (notification Pause action).
    fn pause_all(&self) -> CoreFuture<'_, ()>;
    /// Resumes all torrents (notification Resume action).
    fn resume_all(&self) -> CoreFuture<'_, ()>;
}

impl MobileCore for Core {
    fn set_transfer_conditions(
        &self,
        conditions: MobileConditions,
    ) -> CoreFuture<'_, Vec<TransferBlocker>> {
        Box::pin(async move { Core::set_transfer_conditions(self, conditions).await })
    }

    fn transfer_blockers(&self) -> CoreFuture<'_, Vec<TransferBlocker>> {
        Box::pin(async move { Core::transfer_blockers(self).await })
    }

    fn transfer_work(&self) -> CoreFuture<'_, TransferWork> {
        Box::pin(async move { Core::transfer_work(self).await })
    }

    fn pause_all(&self) -> CoreFuture<'_, ()> {
        Box::pin(async move { Core::pause_all(self).await.map(|_| ()) })
    }

    fn resume_all(&self) -> CoreFuture<'_, ()> {
        Box::pin(async move { Core::resume_all(self).await.map(|_| ()) })
    }
}

/// Sink for external sources delivered through Android intents.
///
/// The production implementation is [`crate::desktop::ShellDesktop`], so
/// Android intents enter the same validated external-source queue the UI
/// already consumes for desktop deep links and file associations.
pub(crate) trait MobileExternalSink: Send + Sync {
    /// Validates and queues ready intents, logging rejected ones with stable
    /// rule tokens.
    fn ingest_external_intents(&self, intents: &[ExternalIntent]);
}

impl MobileExternalSink for crate::desktop::ShellDesktop {
    fn ingest_external_intents(&self, intents: &[ExternalIntent]) {
        crate::desktop::ShellDesktop::ingest_external_intents(self, intents);
    }
}

/// Side effect the core must apply for an observed notification action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlannerEffect {
    PauseAll,
    ResumeAll,
}

/// Action planned for the foreground service from the current snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ForegroundAction {
    Start(ForegroundRequest),
    Update(ForegroundRequest),
    Stop,
}

/// A foreground start that the platform has accepted but not yet confirmed.
#[derive(Debug, Clone)]
struct PendingStart {
    request: ForegroundRequest,
    base_action_seq: u64,
    base_start_count: u32,
    base_updated_at_ms: u64,
    base_error: String,
    requested_at_ms: u64,
}

/// Pure foreground-service planner.
///
/// It owns the notification state machine: which notification is currently
/// posted, how native notification actions translate into core effects, when a
/// foreground start succeeds, fails, or times out, and how often speed-only
/// updates are pushed.
#[derive(Debug, Default)]
struct MobilePlanner {
    last_action_seq: u64,
    paused_from_notification: bool,
    suppressed: bool,
    dismissed_start_error: String,
    pending_start: Option<PendingStart>,
    current_notification: Option<ForegroundRequest>,
    last_speed_update_ms: Option<u64>,
}

impl MobilePlanner {
    /// Observes a foreground service snapshot and returns the core effects
    /// implied by native notification actions or start completions.
    fn observe_service(&mut self, now_ms: u64, service: &ServiceState) -> Vec<PlannerEffect> {
        let mut effects = Vec::new();
        if let Some(pending) = self.pending_start.clone() {
            let started = service.running
                && service.action_seq > pending.base_action_seq
                && service.start_count > pending.base_start_count
                && service.last_start_error.is_empty();
            if started {
                self.current_notification = Some(pending.request);
                self.last_speed_update_ms = Some(now_ms);
                self.dismissed_start_error.clear();
                self.last_action_seq = self.last_action_seq.max(pending.base_action_seq + 1);
                self.pending_start = None;
            } else {
                let error_changed = !service.last_start_error.is_empty()
                    && (service.last_start_error != pending.base_error
                        || service.updated_at_ms != pending.base_updated_at_ms
                        || service.action_seq > pending.base_action_seq
                        || service.start_count > pending.base_start_count);
                if error_changed {
                    self.suppressed = true;
                    self.current_notification = None;
                    self.dismissed_start_error
                        .clone_from(&service.last_start_error);
                    self.last_action_seq = self.last_action_seq.max(service.action_seq);
                    self.pending_start = None;
                } else if now_ms.saturating_sub(pending.requested_at_ms) >= PENDING_START_TIMEOUT_MS
                {
                    self.suppressed = true;
                    self.current_notification = None;
                    self.pending_start = None;
                } else {
                    return effects;
                }
            }
        }
        if service.last_start_error.is_empty() {
            self.dismissed_start_error.clear();
        } else if service.last_start_error != self.dismissed_start_error
            && self.pending_start.is_none()
        {
            self.suppressed = true;
            self.current_notification = None;
            self.dismissed_start_error
                .clone_from(&service.last_start_error);
        }
        if service.action_seq > self.last_action_seq {
            self.last_action_seq = service.action_seq;
            match service.last_action.as_str() {
                "pause" => {
                    self.paused_from_notification = true;
                    effects.push(PlannerEffect::PauseAll);
                }
                "resume" => {
                    self.paused_from_notification = false;
                    effects.push(PlannerEffect::ResumeAll);
                }
                "stop" | "timeout" => {
                    self.paused_from_notification = false;
                    self.suppressed = true;
                    effects.push(PlannerEffect::PauseAll);
                }
                _ => {}
            }
        }
        if !service.running {
            self.current_notification = None;
            self.last_speed_update_ms = None;
            if self.pending_start.is_none() {
                self.paused_from_notification = false;
            }
        }
        effects
    }

    /// Plans the next foreground-service operation, if any.
    fn plan_foreground(
        &mut self,
        now_ms: u64,
        service: &ServiceState,
        work: &TransferWork,
        blockers: &[TransferBlocker],
    ) -> Option<ForegroundAction> {
        if self.pending_start.is_some() {
            return None;
        }
        if work.desired_active > 0 {
            self.paused_from_notification = false;
        }
        let paused = self.paused_from_notification;
        let desired = !self.suppressed && (work.desired_active > 0 || paused);
        let waiting_reason = if paused {
            ""
        } else {
            blockers.first().map_or("", |blocker| blocker.as_str())
        };
        let request = ForegroundRequest {
            downloading: to_u32(work.downloading),
            seeding: to_u32(work.seeding),
            queued: to_u32(work.queued),
            paused,
            waiting_reason: waiting_reason.to_owned(),
            download_bps: work.download_bps.get(),
            upload_bps: work.upload_bps.get(),
        };
        if !desired {
            return service.running.then_some(ForegroundAction::Stop);
        }
        if !service.running {
            return Some(ForegroundAction::Start(request));
        }
        let Some(current) = self.current_notification.as_ref() else {
            return Some(ForegroundAction::Update(request));
        };
        let static_changed = current.downloading != request.downloading
            || current.seeding != request.seeding
            || current.queued != request.queued
            || current.paused != request.paused
            || current.waiting_reason != request.waiting_reason;
        let speeds_changed = current.download_bps != request.download_bps
            || current.upload_bps != request.upload_bps;
        let speeds_due = self
            .last_speed_update_ms
            .is_none_or(|last| now_ms >= last.saturating_add(NOTIFICATION_SPEED_INTERVAL_MS));
        if static_changed || (speeds_changed && speeds_due) {
            Some(ForegroundAction::Update(request))
        } else {
            None
        }
    }

    /// Records that an update notification was applied at `now_ms`.
    fn mark_update_applied(&mut self, request: ForegroundRequest, now_ms: u64) {
        self.current_notification = Some(request);
        self.last_speed_update_ms = Some(now_ms);
    }

    /// Records that the service stopped cleanly.
    fn mark_stopped(&mut self, snapshot: &ServiceState) {
        self.current_notification = None;
        self.last_speed_update_ms = None;
        self.paused_from_notification = false;
        self.last_action_seq = self.last_action_seq.max(snapshot.action_seq);
    }

    /// Records a foreground start request and captures its confirmation baseline.
    fn begin_start(&mut self, now_ms: u64, request: ForegroundRequest, service: &ServiceState) {
        self.current_notification = None;
        self.last_speed_update_ms = None;
        self.last_action_seq = self.last_action_seq.max(service.action_seq);
        self.pending_start = Some(PendingStart {
            request,
            base_action_seq: service.action_seq,
            base_start_count: service.start_count,
            base_updated_at_ms: service.updated_at_ms,
            base_error: service.last_start_error.clone(),
            requested_at_ms: now_ms,
        });
    }

    /// Records that a foreground start call itself failed.
    fn abort_start_with_error(&mut self) {
        self.pending_start = None;
        self.suppressed = true;
        self.current_notification = None;
        self.last_speed_update_ms = None;
    }

    /// Records that the service rejected a notification update because it was
    /// no longer running, forcing a fresh update on the next plan.
    fn mark_notification_lost(&mut self) {
        self.current_notification = None;
        self.last_speed_update_ms = None;
    }

    /// Forces the next plan to publish the notification again.
    fn clear_notification(&mut self) {
        self.current_notification = None;
        self.last_speed_update_ms = None;
    }

    /// Re-enables planning after an explicit resume or app foreground event.
    fn rearm(&mut self, service_error: &str) {
        self.suppressed = false;
        self.dismissed_start_error.clear();
        self.dismissed_start_error.push_str(service_error);
    }
}

fn to_u32(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Stable rule token describing a platform failure without retaining native
/// error text.
pub(crate) fn platform_error_rule(error: &PlatformError) -> &'static str {
    match error {
        PlatformError::UnsupportedPlatform { .. } => "unsupported",
        PlatformError::Rejected { .. } => "rejected",
        PlatformError::Invoke { .. } => "invoke",
        PlatformError::AppDirectory(_) => "app_directory",
    }
}

fn conditions_from_facts(
    network: &NetworkStatus,
    battery: &BatteryStatus,
    storage: &StorageInfo,
) -> MobileConditions {
    MobileConditions {
        metered: !network.connected || network.metered,
        charging: battery.charging,
        battery_percent: battery.normalized_percent(),
        battery_saver: battery.saver,
        available_storage_bytes: storage.available_bytes_for_storage(),
        device_idle: battery.device_idle,
    }
}

fn transport_to_dto(transport: NetworkTransport) -> MobileTransportDto {
    match transport {
        NetworkTransport::None => MobileTransportDto::None,
        NetworkTransport::Wifi => MobileTransportDto::Wifi,
        NetworkTransport::Cellular => MobileTransportDto::Cellular,
        NetworkTransport::Ethernet => MobileTransportDto::Ethernet,
        NetworkTransport::Vpn => MobileTransportDto::Vpn,
        NetworkTransport::Bluetooth => MobileTransportDto::Bluetooth,
        NetworkTransport::Usb => MobileTransportDto::Usb,
        NetworkTransport::Other => MobileTransportDto::Other,
    }
}

fn permission_state_to_dto(state: PermissionState) -> MobilePermissionStateDto {
    match state {
        PermissionState::Granted => MobilePermissionStateDto::Granted,
        PermissionState::Denied => MobilePermissionStateDto::Denied,
        PermissionState::Prompt => MobilePermissionStateDto::Prompt,
        PermissionState::PromptWithRationale => MobilePermissionStateDto::PromptWithRationale,
        PermissionState::Unknown => MobilePermissionStateDto::Unknown,
    }
}

enum MobileCommand {
    Status {
        reply: oneshot::Sender<Result<MobileStatusDto, AppError>>,
    },
    Refresh {
        reply: oneshot::Sender<Result<MobileStatusDto, AppError>>,
    },
    Resume {
        reply: oneshot::Sender<Result<MobileStatusDto, AppError>>,
    },
    RequestPermission {
        permission: MobilePermissionDto,
        reply: oneshot::Sender<Result<MobileStatusDto, AppError>>,
    },
    SafeAreaInsets {
        reply: oneshot::Sender<SafeAreaInsetsDto>,
    },
    DynamicColor {
        reply: oneshot::Sender<DynamicColorDto>,
    },
    Resumed,
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

struct PermissionCompletion {
    permission: MobilePermissionDto,
    result: Result<PermissionStates, PlatformError>,
}

/// Handle to the mobile controller actor.
///
/// The actor is spawned only on Android once the core is ready. On all other
/// platforms no controller exists and the shell reports unsupported status.
pub struct MobileController {
    commands: mpsc::Sender<MobileCommand>,
    join: StdMutex<Option<JoinHandle<()>>>,
}

impl MobileController {
    /// Starts the controller actor with bounded queues and a one-second tick.
    pub(crate) fn start(
        platform: Arc<dyn MobilePlatform>,
        core: Arc<dyn MobileCore>,
        external: Arc<dyn MobileExternalSink>,
    ) -> Self {
        let (commands_tx, commands_rx) = mpsc::channel(COMMAND_CAPACITY);
        let (permission_tx, permission_rx) = mpsc::channel(PERMISSION_COMPLETION_CAPACITY);
        let actor = MobileActor::new(platform, core, external, permission_tx);
        let join = crate::spawn_task(actor.run(commands_rx, permission_rx));
        Self {
            commands: commands_tx,
            join: StdMutex::new(Some(join)),
        }
    }

    async fn roundtrip(
        &self,
        build: impl FnOnce(oneshot::Sender<Result<MobileStatusDto, AppError>>) -> MobileCommand,
    ) -> Result<MobileStatusDto, AppError> {
        let (reply, response) = oneshot::channel();
        self.commands
            .send(build(reply))
            .await
            .map_err(|_| mobile_unavailable(RULE_MOBILE_CONTROLLER))?;
        response
            .await
            .map_err(|_| mobile_unavailable(RULE_MOBILE_CONTROLLER))?
    }

    /// Returns the latest mobile platform status.
    pub async fn status(&self) -> Result<MobileStatusDto, AppError> {
        self.roundtrip(|reply| MobileCommand::Status { reply })
            .await
    }

    /// Refreshes conditions, permissions, and the foreground service, then
    /// returns the new status.
    pub async fn refresh(&self) -> Result<MobileStatusDto, AppError> {
        self.roundtrip(|reply| MobileCommand::Refresh { reply })
            .await
    }

    /// Clears a previous start failure and re-evaluates the foreground service.
    pub async fn resume(&self) -> Result<MobileStatusDto, AppError> {
        self.roundtrip(|reply| MobileCommand::Resume { reply })
            .await
    }

    /// Requests one Android runtime permission and returns the updated status.
    pub async fn request_permission(
        &self,
        permission: MobilePermissionDto,
    ) -> Result<MobileStatusDto, AppError> {
        self.roundtrip(|reply| MobileCommand::RequestPermission { permission, reply })
            .await
    }

    /// Returns the current system bar and display cutout insets in CSS pixels.
    ///
    /// Falls back to zeros when the actor has stopped or the platform rejects
    /// the query, so the UI keeps its CSS `env(safe-area-inset-*)` fallback.
    pub async fn safe_area_insets(&self) -> SafeAreaInsetsDto {
        let (reply, response) = oneshot::channel();
        if self
            .commands
            .send(MobileCommand::SafeAreaInsets { reply })
            .await
            .is_err()
        {
            return SafeAreaInsetsDto::default();
        }
        response.await.unwrap_or_default()
    }

    /// Returns the Android system dynamic-color roles, or an unavailable
    /// payload when the actor has stopped, the platform rejects the query, or
    /// the reported palette is incomplete or malformed.
    pub async fn dynamic_color(&self) -> DynamicColorDto {
        let (reply, response) = oneshot::channel();
        if self
            .commands
            .send(MobileCommand::DynamicColor { reply })
            .await
            .is_err()
        {
            return DynamicColorDto::default();
        }
        response.await.unwrap_or_default()
    }

    /// Notifies the controller that the app returned to the foreground.
    ///
    /// This call never blocks; when the bounded command queue is full or the
    /// actor has stopped, the notification is dropped with a warning.
    pub fn notify_resumed(&self) {
        match self.commands.try_send(MobileCommand::Resumed) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                warn!(
                    operation = "mobile_shell",
                    rule = "resume_queue_full",
                    "resume notification dropped; controller queue full"
                );
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                warn!(
                    operation = "mobile_shell",
                    rule = "resume_controller_closed",
                    "resume notification dropped; controller stopped"
                );
            }
        }
    }

    /// Shuts the controller actor down within a short bounded grace period,
    /// aborting and joining it when it does not acknowledge in time.
    pub async fn shutdown(&self) {
        let (reply, response) = oneshot::channel();
        let sent = tokio::time::timeout(
            SHUTDOWN_SEND_TIMEOUT,
            self.commands.send(MobileCommand::Shutdown { reply }),
        )
        .await;
        if let Ok(Ok(())) = sent {
            let _ = tokio::time::timeout(SHUTDOWN_REPLY_TIMEOUT, response).await;
        }
        let handle = self
            .join
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            handle.abort();
            if handle.await.is_err() {
                // The actor was aborted by design after the grace period.
            }
        }
    }
}

struct MobileActor {
    platform: Arc<dyn MobilePlatform>,
    core: Arc<dyn MobileCore>,
    external: Arc<dyn MobileExternalSink>,
    planner: MobilePlanner,
    start_error: Option<String>,
    network: NetworkStatus,
    battery: BatteryStatus,
    storage: StorageInfo,
    permissions: PermissionStates,
    conditions: MobileConditions,
    conditions_initialized: bool,
    blockers: Vec<TransferBlocker>,
    service: ServiceState,
    started_at: tokio::time::Instant,
    permission_tx: mpsc::Sender<PermissionCompletion>,
    permission_task: Option<JoinHandle<()>>,
    permission_reply: Option<oneshot::Sender<Result<MobileStatusDto, AppError>>>,
}

impl Drop for MobileActor {
    fn drop(&mut self) {
        if let Some(task) = self.permission_task.take() {
            task.abort();
        }
    }
}

impl MobileActor {
    fn new(
        platform: Arc<dyn MobilePlatform>,
        core: Arc<dyn MobileCore>,
        external: Arc<dyn MobileExternalSink>,
        permission_tx: mpsc::Sender<PermissionCompletion>,
    ) -> Self {
        Self {
            platform,
            core,
            external,
            planner: MobilePlanner::default(),
            start_error: None,
            network: NetworkStatus::default(),
            battery: BatteryStatus::default(),
            storage: StorageInfo::default(),
            permissions: PermissionStates::default(),
            conditions: MobileConditions::default(),
            conditions_initialized: false,
            blockers: Vec::new(),
            service: ServiceState::default(),
            started_at: tokio::time::Instant::now(),
            permission_tx,
            permission_task: None,
            permission_reply: None,
        }
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.started_at.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    async fn run(
        mut self,
        mut commands: mpsc::Receiver<MobileCommand>,
        mut permission_completions: mpsc::Receiver<PermissionCompletion>,
    ) {
        self.drain_external_intents().await;
        self.refresh_all().await;
        let mut ticker =
            tokio::time::interval_at(tokio::time::Instant::now() + TICK_INTERVAL, TICK_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut ticks: u64 = 0;
        loop {
            tokio::select! {
                biased;
                command = commands.recv() => {
                    let Some(command) = command else { break; };
                    if self.handle_command(command).await {
                        break;
                    }
                }
                completion = permission_completions.recv() => {
                    if let Some(completion) = completion {
                        self.finish_permission(completion).await;
                    }
                }
                _ = ticker.tick() => {
                    ticks = ticks.wrapping_add(1);
                    // Warm intents can arrive while the activity stays resumed,
                    // and reads finish asynchronously on the native side, so
                    // every tick drains whatever became ready.
                    self.drain_external_intents().await;
                    if ticks.is_multiple_of(CONDITIONS_TICK_INTERVAL) {
                        self.refresh_conditions().await;
                    }
                    if ticks.is_multiple_of(PERMISSION_TICK_INTERVAL) {
                        self.refresh_permissions().await;
                    }
                    let now = self.now_ms();
                    self.reconcile(now).await;
                }
            }
        }
    }

    async fn drain_external_intents(&mut self) {
        match self.platform.take_external_intents().await {
            Ok(intents) => {
                if !intents.is_empty() {
                    self.external.ingest_external_intents(&intents);
                }
            }
            Err(error) => {
                warn!(
                    operation = "mobile_external_intents",
                    rule = platform_error_rule(&error),
                    "external intent intake failed"
                );
            }
        }
    }

    async fn handle_command(&mut self, command: MobileCommand) -> bool {
        match command {
            MobileCommand::Status { reply } => {
                let _ = reply.send(Ok(self.status_dto()));
                false
            }
            MobileCommand::Refresh { reply } => {
                self.refresh_all().await;
                let _ = reply.send(Ok(self.status_dto()));
                false
            }
            MobileCommand::Resume { reply } => {
                self.resume().await;
                let _ = reply.send(Ok(self.status_dto()));
                false
            }
            MobileCommand::RequestPermission { permission, reply } => {
                self.begin_permission(permission, reply);
                false
            }
            MobileCommand::SafeAreaInsets { reply } => {
                let insets = match self.platform.safe_area_insets().await {
                    Ok(insets) => safe_area_insets_to_dto(insets),
                    Err(error) => {
                        let rule = platform_error_rule(&error);
                        warn!(
                            operation = "mobile_shell",
                            rule, "safe-area inset query failed; keeping zero native insets"
                        );
                        SafeAreaInsetsDto::default()
                    }
                };
                let _ = reply.send(insets);
                false
            }
            MobileCommand::DynamicColor { reply } => {
                let color = match self.platform.dynamic_color().await {
                    Ok(color) => dynamic_color_to_dto(color),
                    Err(error) => {
                        let rule = platform_error_rule(&error);
                        warn!(
                            operation = "mobile_shell",
                            rule, "system dynamic-color query failed; keeping the seed palette"
                        );
                        DynamicColorDto::default()
                    }
                };
                let _ = reply.send(color);
                false
            }
            MobileCommand::Resumed => {
                self.resume().await;
                // Warm intents arrive through onNewIntent before onResume.
                self.drain_external_intents().await;
                false
            }
            MobileCommand::Shutdown { reply } => {
                self.shutdown_inner().await;
                let _ = reply.send(());
                true
            }
        }
    }

    async fn shutdown_inner(&mut self) {
        if let Some(task) = self.permission_task.take() {
            task.abort();
            let _ = task.await;
        }
        if let Some(reply) = self.permission_reply.take() {
            let _ = reply.send(Err(mobile_unavailable(RULE_MOBILE_CONTROLLER)));
        }
    }

    fn begin_permission(
        &mut self,
        permission: MobilePermissionDto,
        reply: oneshot::Sender<Result<MobileStatusDto, AppError>>,
    ) {
        if self.permission_task.is_some() {
            let _ = reply.send(Err(mobile_permission_failed(RULE_MOBILE_PERMISSION_BUSY)));
            return;
        }
        let alias = match permission {
            MobilePermissionDto::Notifications => "postNotification",
            MobilePermissionDto::LocalNetwork => "localNetwork",
        };
        let platform = Arc::clone(&self.platform);
        let completions = self.permission_tx.clone();
        let task = crate::spawn_task(async move {
            let result = platform.request_permissions(alias).await;
            if completions
                .send(PermissionCompletion { permission, result })
                .await
                .is_err()
            {
                debug!(
                    operation = "mobile_permission",
                    "permission completion receiver closed"
                );
            }
        });
        self.permission_task = Some(task);
        self.permission_reply = Some(reply);
    }

    async fn finish_permission(&mut self, completion: PermissionCompletion) {
        if let Some(task) = self.permission_task.take()
            && let Err(error) = task.await
            && !error.is_cancelled()
        {
            warn!(
                operation = "mobile_permission",
                rule = "task_failed",
                "permission task failed"
            );
        }
        let Some(reply) = self.permission_reply.take() else {
            return;
        };
        let result = match completion.result {
            Ok(states) => {
                self.permissions = states;
                self.planner.clear_notification();
                Ok(self.status_dto())
            }
            Err(error) => {
                let rule = platform_error_rule(&error);
                let response = match error {
                    PlatformError::UnsupportedPlatform { .. } => {
                        mobile_unsupported(RULE_MOBILE_NOT_ANDROID)
                    }
                    PlatformError::Rejected { .. } => {
                        mobile_permission_failed(RULE_MOBILE_PERMISSION_REJECTED)
                    }
                    PlatformError::Invoke { .. } | PlatformError::AppDirectory(_) => {
                        mobile_permission_failed(RULE_MOBILE_PLATFORM)
                    }
                };
                warn!(
                    operation = "mobile_permission",
                    rule,
                    permission = Self::permission_label(completion.permission),
                    "permission request failed"
                );
                Err(response)
            }
        };
        let _ = reply.send(result);
    }

    fn permission_label(permission: MobilePermissionDto) -> &'static str {
        match permission {
            MobilePermissionDto::Notifications => "notifications",
            MobilePermissionDto::LocalNetwork => "local_network",
        }
    }

    async fn refresh_all(&mut self) {
        self.refresh_conditions().await;
        self.refresh_permissions().await;
        let now = self.now_ms();
        self.reconcile(now).await;
    }

    async fn refresh_conditions(&mut self) {
        let (network, battery, storage) = tokio::join!(
            self.platform.network_status(),
            self.platform.battery_status(),
            self.platform.storage_info(),
        );
        self.network = match network {
            Ok(status) => status,
            Err(error) => {
                warn!(
                    operation = "mobile_conditions",
                    component = "network",
                    rule = platform_error_rule(&error),
                    "network facts unavailable; using fail-closed defaults"
                );
                NetworkStatus::default()
            }
        };
        self.battery = match battery {
            Ok(status) => status,
            Err(error) => {
                warn!(
                    operation = "mobile_conditions",
                    component = "battery",
                    rule = platform_error_rule(&error),
                    "battery facts unavailable; using fail-closed defaults"
                );
                BatteryStatus::default()
            }
        };
        self.storage = match storage {
            Ok(info) => info,
            Err(error) => {
                warn!(
                    operation = "mobile_conditions",
                    component = "storage",
                    rule = platform_error_rule(&error),
                    "storage facts unavailable; using fail-closed defaults"
                );
                StorageInfo::default()
            }
        };
        let conditions = conditions_from_facts(&self.network, &self.battery, &self.storage);
        if !self.conditions_initialized || conditions != self.conditions {
            match self.core.set_transfer_conditions(conditions).await {
                Ok(blockers) => {
                    self.conditions = conditions;
                    self.blockers = blockers;
                    self.conditions_initialized = true;
                }
                Err(_) => {
                    warn!(
                        operation = "mobile_conditions",
                        rule = "core_rejected",
                        "core rejected transfer conditions"
                    );
                }
            }
        } else {
            match self.core.transfer_blockers().await {
                Ok(blockers) => self.blockers = blockers,
                Err(_) => {
                    warn!(
                        operation = "mobile_conditions",
                        rule = "core_rejected",
                        "core rejected transfer blocker query"
                    );
                }
            }
        }
    }

    async fn refresh_permissions(&mut self) {
        match self.platform.permission_states().await {
            Ok(states) => self.permissions = states,
            Err(error) => {
                warn!(
                    operation = "mobile_shell",
                    component = "permissions",
                    rule = platform_error_rule(&error),
                    "permission states unavailable"
                );
            }
        }
    }

    async fn poll_service(&mut self) {
        match self.platform.service_state().await {
            Ok(service) => self.service = service,
            Err(error) => {
                warn!(
                    operation = "mobile_shell",
                    component = "foreground",
                    rule = platform_error_rule(&error),
                    "foreground service state unavailable"
                );
            }
        }
    }

    async fn resume(&mut self) {
        self.start_error = None;
        self.poll_service().await;
        let service_error = self.service.last_start_error.clone();
        self.planner.rearm(&service_error);
        let now = self.now_ms();
        let effects = self.planner.observe_service(now, &self.service);
        self.apply_effects(effects).await;
        self.refresh_conditions().await;
        self.refresh_permissions().await;
        self.reconcile(now).await;
    }

    async fn apply_effects(&mut self, effects: Vec<PlannerEffect>) {
        for effect in effects {
            match effect {
                PlannerEffect::PauseAll => {
                    if self.core.pause_all().await.is_err() {
                        warn!(
                            operation = "mobile_action",
                            rule = "pause_failed",
                            "core rejected pause_all"
                        );
                    }
                }
                PlannerEffect::ResumeAll => {
                    if self.core.resume_all().await.is_err() {
                        warn!(
                            operation = "mobile_action",
                            rule = "resume_failed",
                            "core rejected resume_all"
                        );
                    }
                }
            }
        }
    }

    async fn observe_current_service(&mut self, now_ms: u64) {
        match self.platform.service_state().await {
            Ok(service) => {
                self.service = service;
                let effects = self.planner.observe_service(now_ms, &self.service);
                self.apply_effects(effects).await;
            }
            Err(error) => {
                warn!(
                    operation = "mobile_shell",
                    component = "foreground",
                    rule = platform_error_rule(&error),
                    "foreground service state unavailable"
                );
            }
        }
    }

    async fn reconcile(&mut self, now_ms: u64) {
        self.observe_current_service(now_ms).await;
        if self.planner.pending_start.is_some() {
            return;
        }
        let Ok(work) = self.core.transfer_work().await else {
            warn!(
                operation = "mobile_shell",
                component = "work",
                rule = "core_rejected",
                "transfer work unavailable"
            );
            return;
        };
        let Some(action) =
            self.planner
                .plan_foreground(now_ms, &self.service, &work, &self.blockers)
        else {
            return;
        };
        match action {
            ForegroundAction::Start(request) => {
                self.planner
                    .begin_start(now_ms, request.clone(), &self.service);
                match self.platform.start_foreground(request).await {
                    Ok(service) => {
                        self.start_error = None;
                        self.service = service;
                        let effects = self.planner.observe_service(now_ms, &self.service);
                        self.apply_effects(effects).await;
                    }
                    Err(error) => {
                        let token = match error {
                            PlatformError::UnsupportedPlatform { .. } => "unsupported",
                            _ => "start_failed",
                        };
                        self.start_error = Some(token.to_owned());
                        self.planner.abort_start_with_error();
                        warn!(
                            operation = "mobile_shell",
                            component = "foreground",
                            rule = token,
                            "foreground start failed"
                        );
                    }
                }
            }
            ForegroundAction::Update(request) => {
                match self.platform.update_foreground(request.clone()).await {
                    Ok(service) => {
                        self.service = service;
                        let effects = self.planner.observe_service(now_ms, &self.service);
                        self.apply_effects(effects).await;
                        self.planner.mark_update_applied(request, now_ms);
                    }
                    Err(PlatformError::Rejected { code, .. }) if code == "SERVICE_NOT_RUNNING" => {
                        self.planner.mark_notification_lost();
                    }
                    Err(error) => {
                        warn!(
                            operation = "mobile_shell",
                            component = "foreground",
                            rule = platform_error_rule(&error),
                            "foreground notification update failed"
                        );
                        self.planner.mark_update_applied(request, now_ms);
                    }
                }
            }
            ForegroundAction::Stop => match self.platform.stop_foreground().await {
                Ok(service) => {
                    self.service = service;
                    self.planner.mark_stopped(&self.service);
                }
                Err(error) => {
                    warn!(
                        operation = "mobile_shell",
                        component = "foreground",
                        rule = platform_error_rule(&error),
                        "foreground stop failed"
                    );
                }
            },
        }
    }

    fn status_dto(&self) -> MobileStatusDto {
        let available = self.storage.available_bytes_for_storage();
        let last_start_error = if self.service.last_start_error.is_empty() {
            self.start_error.clone().unwrap_or_default()
        } else {
            self.service.last_start_error.clone()
        };
        MobileStatusDto {
            supported: true,
            blockers: self.blockers.iter().copied().map(blocker_to_dto).collect(),
            network: MobileNetworkDto {
                connected: self.network.connected,
                metered: self.network.metered,
                transport: transport_to_dto(self.network.transport),
            },
            battery: MobileBatteryDto {
                percent: self.battery.normalized_percent(),
                charging: self.battery.charging,
                saver: self.battery.saver,
                device_idle: self.battery.device_idle,
            },
            storage: MobileStorageDto {
                available_bytes: available,
                low: available.is_none_or(|bytes| bytes < LOW_STORAGE_THRESHOLD_BYTES),
                threshold_bytes: LOW_STORAGE_THRESHOLD_BYTES,
            },
            permissions: MobilePermissionsDto {
                notifications: permission_state_to_dto(self.permissions.post_notification),
                local_network: permission_state_to_dto(self.permissions.local_network),
            },
            foreground: MobileForegroundDto {
                running: self.service.running,
                paused: self.service.paused,
                last_action: self.service.last_action.clone(),
                timed_out: self.service.timed_out,
                last_start_error,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use swarm_core::MobileSettings;
    use swarm_domain::Rate;
    use swarm_ipc::mobile::{
        CODE_MOBILE_PERMISSION_FAILED, CODE_MOBILE_UNSUPPORTED, MobileBlockerDto,
    };

    use super::*;

    fn plan_request(downloading: u32, paused: bool, waiting_reason: &str) -> ForegroundRequest {
        ForegroundRequest {
            downloading,
            seeding: 0,
            queued: 0,
            paused,
            waiting_reason: waiting_reason.to_owned(),
            download_bps: 0,
            upload_bps: 0,
        }
    }

    fn work(desired_active: u64, downloading: u64, bps: u64) -> TransferWork {
        TransferWork {
            desired_active,
            downloading,
            seeding: 0,
            queued: 0,
            paused: 0,
            download_bps: Rate::new(bps),
            upload_bps: Rate::new(0),
        }
    }

    fn service(running: bool, action_seq: u64, last_action: &str) -> ServiceState {
        ServiceState {
            running,
            action_seq,
            last_action: last_action.to_owned(),
            ..ServiceState::default()
        }
    }

    #[test]
    fn planner_starts_updates_throttles_speeds_and_stops() {
        let mut planner = MobilePlanner::default();
        let stopped = service(false, 0, "none");
        let active = work(1, 1, 100);
        let start = planner
            .plan_foreground(0, &stopped, &active, &[])
            .expect("start planned");
        let ForegroundAction::Start(request) = start else {
            panic!("expected start");
        };
        assert_eq!(request.downloading, 1);
        assert!(!request.paused);

        planner.begin_start(0, request.clone(), &stopped);
        assert_eq!(planner.plan_foreground(0, &stopped, &active, &[]), None);
        let mut started = service(true, 1, "start");
        started.start_count = 1;
        let effects = planner.observe_service(0, &started);
        assert_eq!(effects, Vec::new());
        assert!(planner.pending_start.is_none());

        assert_eq!(
            planner.plan_foreground(0, &started, &active, &[]),
            None,
            "unchanged work produces no update"
        );

        let faster = work(1, 1, 500);
        assert_eq!(
            planner.plan_foreground(1_000, &started, &faster, &[]),
            None,
            "speed-only update waits for the interval"
        );
        let ForegroundAction::Update(updated) = planner
            .plan_foreground(5_000, &started, &faster, &[])
            .expect("speed update due")
        else {
            panic!("expected update");
        };
        assert_eq!(updated.download_bps, 500);
        planner.mark_update_applied(updated, 5_000);

        let static_change = work(2, 2, 500);
        let ForegroundAction::Update(updated) = planner
            .plan_foreground(5_100, &started, &static_change, &[])
            .expect("static change updates immediately")
        else {
            panic!("expected update");
        };
        planner.mark_update_applied(updated, 5_100);

        let idle = work(0, 0, 0);
        assert_eq!(
            planner.plan_foreground(5_200, &started, &idle, &[]),
            Some(ForegroundAction::Stop)
        );
        let mut stopped_after = started.clone();
        stopped_after.running = false;
        stopped_after.action_seq = 2;
        stopped_after.last_action = "stop".into();
        planner.mark_stopped(&stopped_after);
        assert!(planner.current_notification.is_none());
        assert_eq!(
            planner.plan_foreground(5_300, &stopped_after, &idle, &[]),
            None
        );
    }

    #[test]
    fn planner_waits_for_blockers_and_clears_reason_when_paused() {
        let mut planner = MobilePlanner::default();
        let stopped = service(false, 0, "none");
        let active = work(1, 1, 0);
        let blockers = vec![TransferBlocker::WifiOnly, TransferBlocker::LowStorage];
        let Some(ForegroundAction::Start(request)) =
            planner.plan_foreground(0, &stopped, &active, &blockers)
        else {
            panic!("expected start");
        };
        assert_eq!(request.waiting_reason, "wifi_only");
        planner.begin_start(0, request, &stopped);
        let mut started = service(true, 1, "start");
        started.start_count = 1;
        started.paused = true;
        started.last_action = "pause".into();
        started.action_seq = 2;
        planner.observe_service(0, &started);
        assert!(planner.paused_from_notification);
        // `PauseAll` clears active intents in the core before the next plan.
        let paused_work = work(0, 0, 0);
        let Some(ForegroundAction::Update(request)) =
            planner.plan_foreground(1, &started, &paused_work, &blockers)
        else {
            panic!("expected paused update");
        };
        assert!(request.paused);
        assert_eq!(request.waiting_reason, "");
    }

    #[test]
    fn planner_translates_native_actions_to_effects_once() {
        let mut planner = MobilePlanner::default();
        let paused = service(true, 1, "pause");
        assert_eq!(
            planner.observe_service(0, &paused),
            vec![PlannerEffect::PauseAll]
        );
        assert!(planner.paused_from_notification);
        assert_eq!(planner.observe_service(1_000, &paused), Vec::new());

        let resumed = service(true, 2, "resume");
        assert_eq!(
            planner.observe_service(2_000, &resumed),
            vec![PlannerEffect::ResumeAll]
        );
        assert!(!planner.paused_from_notification);

        let stopped = service(false, 3, "stop");
        assert_eq!(
            planner.observe_service(3_000, &stopped),
            vec![PlannerEffect::PauseAll]
        );
        assert!(planner.suppressed);
        assert!(!planner.paused_from_notification);
    }

    #[test]
    fn planner_pending_start_times_out_and_reports_service_errors() {
        let mut planner = MobilePlanner::default();
        let stopped = service(false, 0, "none");
        let request = plan_request(1, false, "");
        planner.begin_start(1_000, request, &stopped);
        assert_eq!(planner.observe_service(10_999, &stopped), Vec::new());
        assert!(planner.pending_start.is_some());
        assert_eq!(planner.observe_service(11_000, &stopped), Vec::new());
        assert!(planner.pending_start.is_none());
        assert!(planner.suppressed);
        assert!(planner.current_notification.is_none());

        let mut planner = MobilePlanner::default();
        planner.begin_start(0, plan_request(1, false, ""), &stopped);
        let mut failed = stopped.clone();
        failed.action_seq = 1;
        failed.start_count = 1;
        failed.last_start_error = "SecurityException: missing permission".into();
        failed.updated_at_ms = 42;
        assert_eq!(planner.observe_service(100, &failed), Vec::new());
        assert!(planner.pending_start.is_none());
        assert!(planner.suppressed);
        assert_eq!(planner.dismissed_start_error, failed.last_start_error);

        planner.rearm(&failed.last_start_error);
        assert!(!planner.suppressed);
        assert_eq!(planner.observe_service(200, &failed), Vec::new());
        assert!(!planner.suppressed);

        let mut recovered = failed.clone();
        recovered.last_start_error.clear();
        planner.rearm("old error");
        assert_eq!(planner.observe_service(300, &recovered), Vec::new());
        assert_eq!(planner.dismissed_start_error, "");
    }

    #[allow(clippy::struct_excessive_bools)]
    struct FakePlatformInner {
        network: NetworkStatus,
        battery: BatteryStatus,
        storage: StorageInfo,
        permissions: PermissionStates,
        service: ServiceState,
        last_request: Option<ForegroundRequest>,
        start_behavior: StartBehavior,
        update_behavior: UpdateBehavior,
        request_behavior: PermissionRequestBehavior,
        network_failure: bool,
        storage_failure: bool,
        permission_states_failure: bool,
        safe_area_insets: SafeAreaInsets,
        safe_area_insets_failure: bool,
        dynamic_color: DynamicColor,
        dynamic_color_failure: bool,
        stop_failure: bool,
        permission_gate: Option<Arc<tokio::sync::Notify>>,
        actions: Vec<String>,
        permission_requests: Vec<String>,
        external_intents: VecDeque<Vec<ExternalIntent>>,
        external_intents_failure: bool,
        external_intents_calls: usize,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum StartBehavior {
        Auto,
        Deferred,
        Unsupported,
        Rejected,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum UpdateBehavior {
        Ok,
        NotRunning,
        Rejected,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum PermissionRequestBehavior {
        Grant,
        Reject,
        Unsupported,
    }

    #[derive(Clone)]
    struct FakePlatform {
        inner: Arc<StdMutex<FakePlatformInner>>,
    }

    impl FakePlatform {
        fn new() -> Self {
            let inner = FakePlatformInner {
                network: NetworkStatus {
                    connected: true,
                    transport: NetworkTransport::Wifi,
                    validated: true,
                    metered: false,
                    vpn_active: false,
                    available_transports: vec![NetworkTransport::Wifi],
                    change_seq: 1,
                },
                battery: BatteryStatus {
                    percent: Some(80),
                    charging: true,
                    saver: false,
                    device_idle: false,
                },
                storage: StorageInfo {
                    platform: "android".into(),
                    app_specific_external_dir: Some("/files".into()),
                    internal_files_dir: "/internal".into(),
                    external_storage_state: "mounted".into(),
                    external_available_bytes: Some(2_000_000_000),
                    internal_available_bytes: Some(100),
                    ..StorageInfo::default()
                },
                permissions: PermissionStates {
                    post_notification: PermissionState::Prompt,
                    local_network: PermissionState::Prompt,
                },
                service: ServiceState::default(),
                last_request: None,
                start_behavior: StartBehavior::Auto,
                update_behavior: UpdateBehavior::Ok,
                request_behavior: PermissionRequestBehavior::Grant,
                network_failure: false,
                storage_failure: false,
                permission_states_failure: false,
                safe_area_insets: SafeAreaInsets::default(),
                safe_area_insets_failure: false,
                dynamic_color: DynamicColor::default(),
                dynamic_color_failure: false,
                stop_failure: false,
                permission_gate: None,
                actions: Vec::new(),
                permission_requests: Vec::new(),
                external_intents: VecDeque::new(),
                external_intents_failure: false,
                external_intents_calls: 0,
            };
            Self {
                inner: Arc::new(StdMutex::new(inner)),
            }
        }

        fn state(&self) -> std::sync::MutexGuard<'_, FakePlatformInner> {
            self.inner.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn set_network(&self, network: NetworkStatus) {
            self.state().network = network;
        }

        fn set_battery(&self, battery: BatteryStatus) {
            self.state().battery = battery;
        }

        fn set_storage(&self, storage: StorageInfo) {
            self.state().storage = storage;
        }

        fn set_permissions(&self, permissions: PermissionStates) {
            self.state().permissions = permissions;
        }

        fn set_start_behavior(&self, behavior: StartBehavior) {
            self.state().start_behavior = behavior;
        }

        fn set_update_behavior(&self, behavior: UpdateBehavior) {
            self.state().update_behavior = behavior;
        }

        fn set_network_failure(&self, failure: bool) {
            self.state().network_failure = failure;
        }

        fn set_storage_failure(&self, failure: bool) {
            self.state().storage_failure = failure;
        }

        fn set_permission_states_failure(&self, failure: bool) {
            self.state().permission_states_failure = failure;
        }

        fn set_safe_area_insets(&self, insets: SafeAreaInsets) {
            self.state().safe_area_insets = insets;
        }

        fn set_safe_area_insets_failure(&self, failure: bool) {
            self.state().safe_area_insets_failure = failure;
        }

        fn set_dynamic_color(&self, color: DynamicColor) {
            self.state().dynamic_color = color;
        }

        fn set_dynamic_color_failure(&self, failure: bool) {
            self.state().dynamic_color_failure = failure;
        }

        fn set_request_behavior(&self, behavior: PermissionRequestBehavior) {
            self.state().request_behavior = behavior;
        }

        fn set_permission_gate(&self, gate: Option<Arc<tokio::sync::Notify>>) {
            self.state().permission_gate = gate;
        }

        fn actions(&self) -> Vec<String> {
            self.state().actions.clone()
        }

        fn action_count(&self, name: &str) -> usize {
            self.state()
                .actions
                .iter()
                .filter(|action| action.as_str() == name)
                .count()
        }

        fn permission_requests(&self) -> Vec<String> {
            self.state().permission_requests.clone()
        }

        fn push_external_intents(&self, intents: Vec<ExternalIntent>) {
            self.state().external_intents.push_back(intents);
        }

        fn set_external_intents_failure(&self, failure: bool) {
            self.state().external_intents_failure = failure;
        }

        fn external_intents_calls(&self) -> usize {
            self.state().external_intents_calls
        }

        fn last_request(&self) -> Option<ForegroundRequest> {
            self.state().last_request.clone()
        }

        fn apply_native_action(&self, action: &str, paused: bool) {
            let mut state = self.state();
            state.service.running = true;
            state.service.paused = paused;
            state.service.last_action = action.to_owned();
            state.service.action_seq += 1;
            state.service.updated_at_ms += 1;
        }

        fn apply_timeout(&self) {
            let mut state = self.state();
            state.service.running = false;
            state.service.paused = false;
            state.service.timed_out = true;
            state.service.timeout_count += 1;
            state.service.last_action = "timeout".into();
            state.service.action_seq += 1;
            state.service.updated_at_ms += 1;
        }

        fn complete_deferred_start(&self) {
            let mut state = self.state();
            let request = state.last_request.clone().unwrap_or_default();
            state.service.running = true;
            state.service.paused = request.paused;
            state.service.last_action = "start".into();
            state.service.action_seq += 1;
            state.service.start_count += 1;
            state.service.timed_out = false;
            state.service.last_start_error.clear();
            state.service.downloading = request.downloading;
            state.service.seeding = request.seeding;
            state.service.queued = request.queued;
            state.service.waiting_reason = request.waiting_reason;
            state.service.download_bps = request.download_bps;
            state.service.upload_bps = request.upload_bps;
            state.service.updated_at_ms += 1;
        }
    }

    impl MobilePlatform for FakePlatform {
        fn network_status(&self) -> PlatformFuture<'_, NetworkStatus> {
            Box::pin(async move {
                let state = self.state();
                if state.network_failure {
                    Err(PlatformError::Invoke {
                        command: "getNetworkStatus",
                        message: "CANARY-PLATFORM-TEXT".into(),
                    })
                } else {
                    Ok(state.network.clone())
                }
            })
        }

        fn battery_status(&self) -> PlatformFuture<'_, BatteryStatus> {
            Box::pin(async move { Ok(self.state().battery) })
        }

        fn storage_info(&self) -> PlatformFuture<'_, StorageInfo> {
            Box::pin(async move {
                let state = self.state();
                if state.storage_failure {
                    return Err(PlatformError::Invoke {
                        command: "getStorageInfo",
                        message: "CANARY-PLATFORM-TEXT".into(),
                    });
                }
                Ok(state.storage.clone())
            })
        }

        fn permission_states(&self) -> PlatformFuture<'_, PermissionStates> {
            Box::pin(async move {
                let state = self.state();
                if state.permission_states_failure {
                    Err(PlatformError::Invoke {
                        command: "checkPermissions",
                        message: "CANARY-PLATFORM-TEXT".into(),
                    })
                } else {
                    Ok(state.permissions.clone())
                }
            })
        }

        fn request_permissions(&self, alias: &'static str) -> PlatformFuture<'_, PermissionStates> {
            Box::pin(async move {
                let gate = {
                    let mut state = self.state();
                    state.permission_requests.push(alias.to_owned());
                    state.permission_gate.clone()
                };
                if let Some(gate) = gate {
                    gate.notified().await;
                }
                let mut state = self.state();
                match state.request_behavior {
                    PermissionRequestBehavior::Grant => {
                        match alias {
                            "postNotification" => {
                                state.permissions.post_notification = PermissionState::Granted;
                            }
                            "localNetwork" => {
                                state.permissions.local_network = PermissionState::Granted;
                            }
                            _ => {}
                        }
                        Ok(state.permissions.clone())
                    }
                    PermissionRequestBehavior::Reject => Err(PlatformError::Rejected {
                        command: "requestPermissions",
                        code: "PERMISSION_DENIED".into(),
                        message: "CANARY-PLATFORM-TEXT".into(),
                    }),
                    PermissionRequestBehavior::Unsupported => {
                        Err(PlatformError::UnsupportedPlatform {
                            operation: "request_permissions",
                        })
                    }
                }
            })
        }

        fn service_state(&self) -> PlatformFuture<'_, ServiceState> {
            Box::pin(async move { Ok(self.state().service.clone()) })
        }

        fn start_foreground(&self, request: ForegroundRequest) -> PlatformFuture<'_, ServiceState> {
            Box::pin(async move {
                let mut state = self.state();
                state.actions.push("start".into());
                state.last_request = Some(request.clone());
                match state.start_behavior {
                    StartBehavior::Auto => {
                        state.service.running = true;
                        state.service.paused = request.paused;
                        state.service.last_action = "start".into();
                        state.service.action_seq += 1;
                        state.service.start_count += 1;
                        state.service.timed_out = false;
                        state.service.last_start_error.clear();
                        state.service.downloading = request.downloading;
                        state.service.seeding = request.seeding;
                        state.service.queued = request.queued;
                        state.service.waiting_reason = request.waiting_reason;
                        state.service.download_bps = request.download_bps;
                        state.service.upload_bps = request.upload_bps;
                        state.service.updated_at_ms += 1;
                        Ok(state.service.clone())
                    }
                    StartBehavior::Deferred => Ok(state.service.clone()),
                    StartBehavior::Unsupported => Err(PlatformError::UnsupportedPlatform {
                        operation: "start_foreground",
                    }),
                    StartBehavior::Rejected => Err(PlatformError::Rejected {
                        command: "startForeground",
                        code: "START_FAILED".into(),
                        message: "CANARY-PLATFORM-TEXT".into(),
                    }),
                }
            })
        }

        fn update_foreground(
            &self,
            request: ForegroundRequest,
        ) -> PlatformFuture<'_, ServiceState> {
            Box::pin(async move {
                let mut state = self.state();
                state.actions.push("update".into());
                state.last_request = Some(request.clone());
                match state.update_behavior {
                    UpdateBehavior::NotRunning => {
                        return Err(PlatformError::Rejected {
                            command: "updateForeground",
                            code: "SERVICE_NOT_RUNNING".into(),
                            message: "CANARY-PLATFORM-TEXT".into(),
                        });
                    }
                    UpdateBehavior::Rejected => {
                        return Err(PlatformError::Rejected {
                            command: "updateForeground",
                            code: "UPDATE_REJECTED".into(),
                            message: "CANARY-PLATFORM-TEXT".into(),
                        });
                    }
                    UpdateBehavior::Ok => {}
                }
                if !state.service.running {
                    return Err(PlatformError::Rejected {
                        command: "updateForeground",
                        code: "SERVICE_NOT_RUNNING".into(),
                        message: "CANARY-PLATFORM-TEXT".into(),
                    });
                }
                state.service.paused = request.paused;
                state.service.downloading = request.downloading;
                state.service.seeding = request.seeding;
                state.service.queued = request.queued;
                state.service.waiting_reason = request.waiting_reason;
                state.service.download_bps = request.download_bps;
                state.service.upload_bps = request.upload_bps;
                state.service.updated_at_ms += 1;
                Ok(state.service.clone())
            })
        }

        fn safe_area_insets(&self) -> PlatformFuture<'_, SafeAreaInsets> {
            Box::pin(async move {
                let state = self.state();
                if state.safe_area_insets_failure {
                    Err(PlatformError::Invoke {
                        command: "getSafeAreaInsets",
                        message: "CANARY-PLATFORM-TEXT".into(),
                    })
                } else {
                    Ok(state.safe_area_insets)
                }
            })
        }

        fn dynamic_color(&self) -> PlatformFuture<'_, DynamicColor> {
            Box::pin(async move {
                let state = self.state();
                if state.dynamic_color_failure {
                    Err(PlatformError::Invoke {
                        command: "getDynamicColor",
                        message: "CANARY-PLATFORM-TEXT".into(),
                    })
                } else {
                    Ok(state.dynamic_color.clone())
                }
            })
        }

        fn stop_foreground(&self) -> PlatformFuture<'_, ServiceState> {
            Box::pin(async move {
                let mut state = self.state();
                state.actions.push("stop".into());
                if state.stop_failure {
                    return Err(PlatformError::Invoke {
                        command: "stopForeground",
                        message: "CANARY-PLATFORM-TEXT".into(),
                    });
                }
                if state.service.running {
                    state.service.running = false;
                    state.service.paused = false;
                    state.service.last_action = "stop".into();
                    state.service.action_seq += 1;
                    state.service.stop_count += 1;
                    state.service.updated_at_ms += 1;
                }
                Ok(state.service.clone())
            })
        }

        fn take_external_intents(&self) -> PlatformFuture<'_, Vec<ExternalIntent>> {
            Box::pin(async move {
                let mut state = self.state();
                state.external_intents_calls += 1;
                if state.external_intents_failure {
                    return Err(PlatformError::Invoke {
                        command: "takeExternalIntents",
                        message: "CANARY-PLATFORM-TEXT".into(),
                    });
                }
                Ok(state.external_intents.pop_front().unwrap_or_default())
            })
        }
    }

    struct FakeCoreState {
        settings: MobileSettings,
        conditions: MobileConditions,
        work: TransferWork,
        saved_active: u64,
        pause_calls: usize,
        resume_calls: usize,
        condition_updates: usize,
        fail_work: bool,
        fail_conditions: bool,
    }

    #[derive(Clone)]
    struct FakeCore {
        inner: Arc<StdMutex<FakeCoreState>>,
    }

    impl FakeCore {
        fn new(settings: MobileSettings, work: TransferWork) -> Self {
            Self {
                inner: Arc::new(StdMutex::new(FakeCoreState {
                    settings,
                    conditions: MobileConditions::default(),
                    work,
                    saved_active: 0,
                    pause_calls: 0,
                    resume_calls: 0,
                    condition_updates: 0,
                    fail_work: false,
                    fail_conditions: false,
                })),
            }
        }

        fn state(&self) -> std::sync::MutexGuard<'_, FakeCoreState> {
            self.inner.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn set_settings(&self, settings: MobileSettings) {
            self.state().settings = settings;
        }

        fn set_work(&self, work: TransferWork) {
            let mut state = self.state();
            state.work = work;
            state.saved_active = 0;
        }

        fn set_fail_work(&self, fail: bool) {
            self.state().fail_work = fail;
        }

        fn set_fail_conditions(&self, fail: bool) {
            self.state().fail_conditions = fail;
        }

        fn pause_calls(&self) -> usize {
            self.state().pause_calls
        }

        fn resume_calls(&self) -> usize {
            self.state().resume_calls
        }

        fn condition_updates(&self) -> usize {
            self.state().condition_updates
        }

        fn conditions(&self) -> MobileConditions {
            self.state().conditions
        }
    }

    impl MobileCore for FakeCore {
        fn set_transfer_conditions(
            &self,
            conditions: MobileConditions,
        ) -> CoreFuture<'_, Vec<TransferBlocker>> {
            Box::pin(async move {
                let mut state = self.state();
                if state.fail_conditions {
                    return Err(CoreError::Unavailable);
                }
                state.conditions = conditions;
                state.condition_updates += 1;
                Ok(swarm_core::transfer_blockers(
                    &state.settings,
                    &state.conditions,
                ))
            })
        }

        fn transfer_blockers(&self) -> CoreFuture<'_, Vec<TransferBlocker>> {
            Box::pin(async move {
                let state = self.state();
                Ok(swarm_core::transfer_blockers(
                    &state.settings,
                    &state.conditions,
                ))
            })
        }

        fn transfer_work(&self) -> CoreFuture<'_, TransferWork> {
            Box::pin(async move {
                let state = self.state();
                if state.fail_work {
                    Err(CoreError::Unavailable)
                } else {
                    Ok(state.work)
                }
            })
        }

        fn pause_all(&self) -> CoreFuture<'_, ()> {
            Box::pin(async move {
                let mut state = self.state();
                state.pause_calls += 1;
                state.saved_active = state.saved_active.max(state.work.desired_active);
                state.work.desired_active = 0;
                state.work.downloading = 0;
                state.work.seeding = 0;
                state.work.queued = 0;
                state.work.paused = state.work.paused.saturating_add(state.saved_active);
                Ok(())
            })
        }

        fn resume_all(&self) -> CoreFuture<'_, ()> {
            Box::pin(async move {
                let mut state = self.state();
                state.resume_calls += 1;
                let restored = state.saved_active;
                state.saved_active = 0;
                state.work.paused = state.work.paused.saturating_sub(restored);
                state.work.desired_active = restored;
                Ok(())
            })
        }
    }

    fn settings(wifi_only: bool, battery_aware: bool) -> MobileSettings {
        MobileSettings {
            wifi_only,
            battery_aware,
        }
    }

    #[derive(Default)]
    struct RecordingExternalSink {
        batches: StdMutex<Vec<Vec<ExternalIntent>>>,
    }

    impl RecordingExternalSink {
        fn batches(&self) -> Vec<Vec<ExternalIntent>> {
            self.batches
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    impl MobileExternalSink for RecordingExternalSink {
        fn ingest_external_intents(&self, intents: &[ExternalIntent]) {
            self.batches
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(intents.to_vec());
        }
    }

    fn spawn_controller_with_sink(
        platform: &FakePlatform,
        core: &FakeCore,
        sink: Arc<dyn MobileExternalSink>,
    ) -> MobileController {
        MobileController::start(Arc::new(platform.clone()), Arc::new(core.clone()), sink)
    }

    fn spawn_controller(platform: &FakePlatform, core: &FakeCore) -> MobileController {
        spawn_controller_with_sink(platform, core, Arc::new(RecordingExternalSink::default()))
    }

    fn magnet_intent(hash_byte: u8) -> ExternalIntent {
        ExternalIntent {
            kind: "magnet".into(),
            text: format!(
                "magnet:?xt=urn:btih:{}",
                format!("{hash_byte:02x}").repeat(20)
            ),
            ..ExternalIntent::default()
        }
    }

    async fn settle() {
        for _ in 0..64 {
            tokio::task::yield_now().await;
        }
    }

    async fn wait_until(mut condition: impl FnMut() -> bool) {
        for _ in 0..256 {
            if condition() {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("condition was not reached within the yield budget");
    }

    #[tokio::test(start_paused = true)]
    async fn controller_refreshes_conditions_and_starts_foreground_service() {
        let platform = FakePlatform::new();
        let core = FakeCore::new(settings(true, true), work(1, 1, 512));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert!(status.supported);
        assert_eq!(status.blockers, Vec::new());
        assert!(status.network.connected);
        assert!(!status.network.metered);
        assert_eq!(status.network.transport, MobileTransportDto::Wifi);
        assert_eq!(status.battery.percent, Some(80));
        assert!(status.battery.charging);
        assert_eq!(status.storage.available_bytes, Some(2_000_000_000));
        assert!(!status.storage.low);
        assert_eq!(status.storage.threshold_bytes, LOW_STORAGE_THRESHOLD_BYTES);
        assert_eq!(
            status.permissions.notifications,
            MobilePermissionStateDto::Prompt
        );
        assert!(status.foreground.running);
        assert_eq!(status.foreground.last_action, "start");
        assert_eq!(status.foreground.last_start_error, "");
        assert_eq!(
            core.conditions(),
            MobileConditions {
                metered: false,
                charging: true,
                battery_percent: Some(80),
                battery_saver: false,
                available_storage_bytes: Some(2_000_000_000),
                device_idle: false,
            }
        );
        assert_eq!(core.condition_updates(), 1);
        assert_eq!(platform.action_count("start"), 1);
        let request = platform.last_request().expect("start request recorded");
        assert_eq!(request.downloading, 1);
        assert_eq!(request.download_bps, 512);
        assert!(!request.paused);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn metered_low_battery_low_storage_blockers_flow_to_status_and_notification() {
        let platform = FakePlatform::new();
        platform.set_network(NetworkStatus {
            connected: true,
            transport: NetworkTransport::Cellular,
            validated: true,
            metered: true,
            vpn_active: false,
            available_transports: vec![NetworkTransport::Cellular],
            change_seq: 2,
        });
        platform.set_battery(BatteryStatus {
            percent: Some(10),
            charging: false,
            saver: false,
            device_idle: false,
        });
        platform.set_storage(StorageInfo {
            platform: "android".into(),
            app_specific_external_dir: Some("/files".into()),
            internal_files_dir: "/internal".into(),
            external_storage_state: "mounted".into(),
            external_available_bytes: Some(1_000),
            ..StorageInfo::default()
        });
        let core = FakeCore::new(settings(true, true), work(1, 1, 0));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert_eq!(
            status.blockers,
            vec![
                MobileBlockerDto::WifiOnly,
                MobileBlockerDto::Battery,
                MobileBlockerDto::LowStorage,
            ]
        );
        assert!(status.network.metered);
        assert_eq!(status.network.transport, MobileTransportDto::Cellular);
        assert_eq!(status.battery.percent, Some(10));
        assert!(!status.battery.charging);
        assert!(status.storage.low);
        assert_eq!(status.storage.available_bytes, Some(1_000));
        let request = platform.last_request().expect("start request");
        assert_eq!(request.waiting_reason, "wifi_only");
        assert_eq!(
            core.conditions(),
            MobileConditions {
                metered: true,
                charging: false,
                battery_percent: Some(10),
                battery_saver: false,
                available_storage_bytes: Some(1_000),
                device_idle: false,
            }
        );

        platform.set_storage(StorageInfo {
            platform: "android".into(),
            app_specific_external_dir: Some("/files".into()),
            internal_files_dir: "/internal".into(),
            external_storage_state: "mounted".into(),
            external_available_bytes: Some(2_000_000_000),
            ..StorageInfo::default()
        });
        core.set_settings(settings(false, false));
        core.set_work(work(0, 0, 0));
        let status = controller.refresh().await.expect("refresh");
        assert_eq!(status.blockers, Vec::new());
        assert!(!status.foreground.running);
        assert_eq!(platform.action_count("start"), 1);
        assert_eq!(platform.action_count("stop"), 1);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn storage_failure_fails_closed_with_low_storage_until_storage_recovers() {
        let platform = FakePlatform::new();
        platform.set_storage_failure(true);
        let core = FakeCore::new(settings(false, false), work(1, 1, 0));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert_eq!(status.blockers, vec![MobileBlockerDto::LowStorage]);
        assert_eq!(status.storage.available_bytes, None);
        assert!(status.storage.low);
        assert_eq!(core.conditions().available_storage_bytes, None);
        let request = platform.last_request().expect("start request");
        assert_eq!(request.waiting_reason, "low_storage");
        assert!(status.foreground.running);
        let rendered = format!("{status:?}");
        assert!(!rendered.contains("CANARY-PLATFORM-TEXT"));

        platform.set_storage_failure(false);
        let status = controller.refresh().await.expect("refresh");
        assert_eq!(status.blockers, Vec::new());
        assert_eq!(status.storage.available_bytes, Some(2_000_000_000));
        assert!(!status.storage.low);
        assert_eq!(
            core.conditions().available_storage_bytes,
            Some(2_000_000_000)
        );
        let request = platform.last_request().expect("update request");
        assert_eq!(request.waiting_reason, "");
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn device_idle_blocks_transfers_and_clears_when_device_wakes() {
        let platform = FakePlatform::new();
        platform.set_battery(BatteryStatus {
            percent: Some(80),
            charging: true,
            saver: false,
            device_idle: true,
        });
        let core = FakeCore::new(settings(false, false), work(1, 1, 0));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert_eq!(status.blockers, vec![MobileBlockerDto::DeviceIdle]);
        assert!(status.battery.device_idle);
        assert!(status.battery.charging);
        assert!(core.conditions().device_idle);
        let request = platform.last_request().expect("start request");
        assert_eq!(request.waiting_reason, "device_idle");
        assert!(status.foreground.running);

        platform.set_battery(BatteryStatus {
            percent: Some(80),
            charging: true,
            saver: false,
            device_idle: false,
        });
        let status = controller.refresh().await.expect("refresh after wake");
        assert_eq!(status.blockers, Vec::new());
        assert!(!status.battery.device_idle);
        assert!(!core.conditions().device_idle);
        let request = platform.last_request().expect("update request");
        assert_eq!(request.waiting_reason, "");
        assert_eq!(platform.action_count("start"), 1);
        assert_eq!(platform.action_count("update"), 1);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn notification_pause_and_resume_actions_drive_core_and_notification() {
        let platform = FakePlatform::new();
        let core = FakeCore::new(settings(false, false), work(1, 1, 0));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert!(status.foreground.running);
        assert!(!status.foreground.paused);

        platform.apply_native_action("pause", true);
        let status = controller.refresh().await.expect("refresh after pause");
        assert_eq!(core.pause_calls(), 1);
        assert!(status.foreground.paused);
        assert_eq!(status.foreground.last_action, "pause");
        let request = platform.last_request().expect("paused update request");
        assert!(request.paused);
        assert_eq!(request.waiting_reason, "");

        platform.apply_native_action("resume", false);
        let status = controller.refresh().await.expect("refresh after resume");
        assert_eq!(core.resume_calls(), 1);
        assert!(!status.foreground.paused);
        assert_eq!(status.foreground.last_action, "resume");
        let request = platform.last_request().expect("resumed update request");
        assert!(!request.paused);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn start_failure_is_suppressed_until_resume() {
        let platform = FakePlatform::new();
        platform.set_start_behavior(StartBehavior::Rejected);
        let core = FakeCore::new(settings(false, false), work(1, 1, 0));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert!(!status.foreground.running);
        assert_eq!(status.foreground.last_start_error, "start_failed");
        assert_eq!(platform.action_count("start"), 1);

        let status = controller.refresh().await.expect("refresh");
        assert!(!status.foreground.running);
        assert_eq!(platform.action_count("start"), 1);

        platform.set_start_behavior(StartBehavior::Auto);
        let status = controller.resume().await.expect("resume");
        assert!(status.foreground.running);
        assert_eq!(status.foreground.last_start_error, "");
        assert_eq!(platform.action_count("start"), 2);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn unsupported_start_reports_unsupported_and_never_retries() {
        let platform = FakePlatform::new();
        platform.set_start_behavior(StartBehavior::Unsupported);
        let core = FakeCore::new(settings(false, false), work(1, 1, 0));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert_eq!(status.foreground.last_start_error, "unsupported");
        let _ = controller.refresh().await.expect("refresh");
        assert_eq!(platform.action_count("start"), 1);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn timeout_notification_action_pauses_all_and_suppresses() {
        let platform = FakePlatform::new();
        let core = FakeCore::new(settings(false, false), work(1, 1, 0));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert!(status.foreground.running);

        platform.apply_timeout();
        let status = controller.refresh().await.expect("refresh after timeout");
        assert_eq!(core.pause_calls(), 1);
        assert!(!status.foreground.running);
        assert!(status.foreground.timed_out);
        assert_eq!(status.foreground.last_action, "timeout");
        assert!(!status.foreground.paused);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn deferred_start_confirms_on_a_later_tick() {
        let platform = FakePlatform::new();
        platform.set_start_behavior(StartBehavior::Deferred);
        let core = FakeCore::new(settings(false, false), work(1, 1, 0));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert!(!status.foreground.running);
        assert_eq!(status.foreground.last_start_error, "");
        assert_eq!(platform.action_count("start"), 1);

        platform.complete_deferred_start();
        tokio::time::advance(Duration::from_secs(1)).await;
        settle().await;
        let status = controller.status().await.expect("status after tick");
        assert!(status.foreground.running);
        assert_eq!(status.foreground.last_action, "start");
        assert_eq!(platform.action_count("start"), 1);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn pending_start_times_out_then_resume_starts_again() {
        let platform = FakePlatform::new();
        platform.set_start_behavior(StartBehavior::Deferred);
        let core = FakeCore::new(settings(false, false), work(1, 1, 0));
        let controller = spawn_controller(&platform, &core);
        let _ = controller.status().await.expect("status");
        assert_eq!(platform.action_count("start"), 1);

        tokio::time::advance(Duration::from_secs(10)).await;
        settle().await;
        let status = controller.status().await.expect("status after timeout");
        assert!(!status.foreground.running);
        assert_eq!(status.foreground.last_start_error, "");
        assert_eq!(platform.action_count("start"), 1);

        platform.set_start_behavior(StartBehavior::Auto);
        let status = controller.resume().await.expect("resume");
        assert!(status.foreground.running);
        assert_eq!(platform.action_count("start"), 2);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn update_rejected_as_not_running_replans_notification() {
        let platform = FakePlatform::new();
        let core = FakeCore::new(settings(false, false), work(1, 1, 0));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert!(status.foreground.running);
        assert_eq!(platform.action_count("start"), 1);

        platform.set_update_behavior(UpdateBehavior::NotRunning);
        core.set_work(work(2, 2, 0));
        let status = controller.refresh().await.expect("refresh");
        assert!(status.foreground.running);
        assert_eq!(platform.action_count("update"), 1);

        platform.set_update_behavior(UpdateBehavior::Ok);
        let status = controller.refresh().await.expect("refresh after recovery");
        assert!(status.foreground.running);
        assert_eq!(platform.action_count("update"), 2);
        assert_eq!(platform.actions(), vec!["start", "update", "update"]);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn rejected_notification_update_keeps_running_state_and_retries_on_change() {
        let platform = FakePlatform::new();
        let core = FakeCore::new(settings(false, false), work(1, 1, 0));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert!(status.foreground.running);

        platform.set_update_behavior(UpdateBehavior::Rejected);
        core.set_work(work(2, 2, 0));
        let status = controller.refresh().await.expect("refresh");
        assert!(status.foreground.running);
        assert_eq!(status.foreground.last_start_error, "");
        assert_eq!(platform.action_count("update"), 1);

        let _ = controller.refresh().await.expect("unchanged refresh");
        assert_eq!(
            platform.action_count("update"),
            1,
            "a failed update is not retried while the notification is unchanged"
        );

        core.set_work(work(3, 3, 0));
        let _ = controller.refresh().await.expect("changed refresh");
        assert_eq!(platform.action_count("update"), 2);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn permission_request_runs_one_at_a_time_and_updates_status() {
        let platform = FakePlatform::new();
        let gate = Arc::new(tokio::sync::Notify::new());
        platform.set_permission_gate(Some(Arc::clone(&gate)));
        let core = FakeCore::new(settings(false, false), work(0, 0, 0));
        let controller = Arc::new(spawn_controller(&platform, &core));
        let _ = controller.status().await.expect("initial status");

        let first = {
            let controller = Arc::clone(&controller);
            tokio::spawn(async move {
                controller
                    .request_permission(MobilePermissionDto::Notifications)
                    .await
            })
        };
        wait_until(|| platform.permission_requests().len() == 1).await;
        let busy = controller
            .request_permission(MobilePermissionDto::LocalNetwork)
            .await
            .expect_err("second concurrent request must be busy");
        assert_eq!(busy.code, CODE_MOBILE_PERMISSION_FAILED);
        assert_eq!(
            busy.details.get("rule").map(String::as_str),
            Some(RULE_MOBILE_PERMISSION_BUSY)
        );
        assert_eq!(platform.permission_requests(), vec!["postNotification"]);

        gate.notify_one();
        let status = first
            .await
            .expect("permission task joins")
            .expect("permission granted");
        assert_eq!(
            status.permissions.notifications,
            MobilePermissionStateDto::Granted
        );
        assert_eq!(
            status.permissions.local_network,
            MobilePermissionStateDto::Prompt
        );

        platform.set_permission_gate(None);
        platform.set_request_behavior(PermissionRequestBehavior::Reject);
        let error = controller
            .request_permission(MobilePermissionDto::LocalNetwork)
            .await
            .expect_err("rejected permission maps to error");
        assert_eq!(error.code, CODE_MOBILE_PERMISSION_FAILED);
        assert_eq!(
            error.details.get("rule").map(String::as_str),
            Some(RULE_MOBILE_PERMISSION_REJECTED)
        );
        let rendered = format!("{error} {error:?}");
        assert!(!rendered.contains("CANARY-PLATFORM-TEXT"));

        platform.set_request_behavior(PermissionRequestBehavior::Unsupported);
        let error = controller
            .request_permission(MobilePermissionDto::LocalNetwork)
            .await
            .expect_err("unsupported permission maps to unsupported");
        assert_eq!(error.code, CODE_MOBILE_UNSUPPORTED);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn platform_failures_fall_back_fail_closed_and_keep_previous_permissions() {
        let platform = FakePlatform::new();
        platform.set_permissions(PermissionStates {
            post_notification: PermissionState::Granted,
            local_network: PermissionState::Denied,
        });
        let core = FakeCore::new(settings(true, false), work(0, 0, 0));
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status");
        assert_eq!(
            status.permissions.notifications,
            MobilePermissionStateDto::Granted
        );
        assert_eq!(
            status.permissions.local_network,
            MobilePermissionStateDto::Denied
        );

        platform.set_network_failure(true);
        platform.set_permission_states_failure(true);
        let status = controller.refresh().await.expect("refresh");
        assert!(!status.network.connected);
        assert_eq!(status.network.transport, MobileTransportDto::None);
        assert_eq!(status.blockers, vec![MobileBlockerDto::WifiOnly]);
        assert_eq!(
            status.permissions.notifications,
            MobilePermissionStateDto::Granted,
            "previous permissions are kept when the refresh fails"
        );
        assert!(core.conditions().metered);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn core_errors_do_not_stop_the_controller() {
        let platform = FakePlatform::new();
        let core = FakeCore::new(settings(false, false), work(1, 1, 0));
        core.set_fail_work(true);
        core.set_fail_conditions(true);
        let controller = spawn_controller(&platform, &core);
        let status = controller.status().await.expect("status still answers");
        assert!(!status.foreground.running);
        assert_eq!(platform.action_count("start"), 0);
        assert_eq!(core.condition_updates(), 0);

        core.set_fail_conditions(false);
        core.set_fail_work(false);
        let status = controller.refresh().await.expect("refresh recovers");
        assert!(status.foreground.running);
        assert_eq!(core.condition_updates(), 1);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn safe_area_insets_are_sanitized_and_fall_back_to_zero_on_error() {
        let platform = FakePlatform::new();
        let core = FakeCore::new(settings(false, false), work(0, 0, 0));
        let controller = spawn_controller(&platform, &core);
        assert_eq!(
            controller.safe_area_insets().await,
            SafeAreaInsetsDto::default()
        );

        platform.set_safe_area_insets(SafeAreaInsets {
            top: 28.5,
            right: -4.0,
            bottom: f64::NAN,
            left: 500.0,
        });
        let insets = controller.safe_area_insets().await;
        assert_eq!(
            insets,
            SafeAreaInsetsDto {
                top: 28.5,
                right: 0.0,
                bottom: 0.0,
                left: 200.0,
            }
        );

        platform.set_safe_area_insets_failure(true);
        assert_eq!(
            controller.safe_area_insets().await,
            SafeAreaInsetsDto::default()
        );
        controller.shutdown().await;
        assert_eq!(
            controller.safe_area_insets().await,
            SafeAreaInsetsDto::default()
        );
    }

    const DYNAMIC_COLOR_ROLES: [&str; 37] = [
        "primary",
        "onPrimary",
        "primaryContainer",
        "onPrimaryContainer",
        "secondary",
        "onSecondary",
        "secondaryContainer",
        "onSecondaryContainer",
        "tertiary",
        "onTertiary",
        "tertiaryContainer",
        "onTertiaryContainer",
        "error",
        "onError",
        "errorContainer",
        "onErrorContainer",
        "background",
        "onBackground",
        "surface",
        "onSurface",
        "surfaceVariant",
        "onSurfaceVariant",
        "surfaceDim",
        "surfaceBright",
        "surfaceContainerLowest",
        "surfaceContainerLow",
        "surfaceContainer",
        "surfaceContainerHigh",
        "surfaceContainerHighest",
        "outline",
        "outlineVariant",
        "inverseSurface",
        "inverseOnSurface",
        "inversePrimary",
        "shadow",
        "scrim",
        "surfaceTint",
    ];

    fn dynamic_color_fixture(light: &str, dark: &str) -> DynamicColor {
        let scheme = |hex: &str| {
            serde_json::Value::Object(
                DYNAMIC_COLOR_ROLES
                    .iter()
                    .map(|role| ((*role).to_owned(), serde_json::json!(hex)))
                    .collect(),
            )
        };
        serde_json::from_value(serde_json::json!({
            "available": true,
            "light": scheme(light),
            "dark": scheme(dark),
        }))
        .expect("dynamic color fixture deserializes")
    }

    #[tokio::test(start_paused = true)]
    async fn dynamic_color_is_sanitized_and_falls_back_when_unavailable_or_failed() {
        let platform = FakePlatform::new();
        let core = FakeCore::new(settings(false, false), work(0, 0, 0));
        let controller = spawn_controller(&platform, &core);
        assert_eq!(controller.dynamic_color().await, DynamicColorDto::default());

        platform.set_dynamic_color(dynamic_color_fixture("#AABBCC", "#ddeeff"));
        let color = controller.dynamic_color().await;
        assert!(color.available);
        let light = color.light.as_ref().expect("light scheme");
        assert_eq!(light.primary, "#aabbcc");
        assert_eq!(light.surface_container_highest, "#aabbcc");
        assert_eq!(light.surface_tint, "#aabbcc");
        let dark = color.dark.as_ref().expect("dark scheme");
        assert_eq!(dark.on_primary_container, "#ddeeff");

        platform.set_dynamic_color(DynamicColor {
            available: true,
            light: Some(DynamicColorScheme::default()),
            dark: Some(DynamicColorScheme::default()),
        });
        assert_eq!(controller.dynamic_color().await, DynamicColorDto::default());

        platform.set_dynamic_color_failure(true);
        assert_eq!(controller.dynamic_color().await, DynamicColorDto::default());
        let status = controller.status().await.expect("controller still answers");
        assert!(status.supported);

        platform.set_dynamic_color_failure(false);
        platform.set_dynamic_color(dynamic_color_fixture("#112233", "#445566"));
        assert!(controller.dynamic_color().await.available);

        controller.shutdown().await;
        assert_eq!(controller.dynamic_color().await, DynamicColorDto::default());
    }

    #[tokio::test(start_paused = true)]
    async fn external_intents_are_drained_at_startup_on_resume_and_on_tick() {
        let platform = FakePlatform::new();
        let core = FakeCore::new(settings(false, false), work(0, 0, 0));
        let cold = magnet_intent(0x0a);
        platform.push_external_intents(vec![cold.clone()]);
        let sink = Arc::new(RecordingExternalSink::default());
        let controller = spawn_controller_with_sink(&platform, &core, sink.clone());

        wait_until(|| sink.batches().len() == 1).await;
        assert_eq!(sink.batches().first(), Some(&vec![cold.clone()]));
        let calls_after_startup = platform.external_intents_calls();
        assert!(calls_after_startup >= 1);

        // The empty drain on the first tick is not forwarded to the sink.
        tokio::time::advance(TICK_INTERVAL).await;
        settle().await;
        assert_eq!(sink.batches().len(), 1);

        let warm = magnet_intent(0x0b);
        platform.push_external_intents(vec![warm.clone()]);
        tokio::time::advance(TICK_INTERVAL).await;
        wait_until(|| sink.batches().len() == 2).await;
        assert_eq!(sink.batches().get(1), Some(&vec![warm.clone()]));

        let resumed = magnet_intent(0x0c);
        platform.push_external_intents(vec![resumed.clone()]);
        controller.notify_resumed();
        wait_until(|| sink.batches().len() == 3).await;
        assert_eq!(sink.batches().get(2), Some(&vec![resumed]));
        assert!(platform.external_intents_calls() > calls_after_startup);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn external_intent_failures_keep_the_controller_running_and_retry_on_tick() {
        let platform = FakePlatform::new();
        let core = FakeCore::new(settings(false, false), work(0, 0, 0));
        platform.set_external_intents_failure(true);
        let sink = Arc::new(RecordingExternalSink::default());
        let controller = spawn_controller_with_sink(&platform, &core, sink.clone());

        let status = controller.status().await.expect("controller still answers");
        assert!(status.supported);
        assert_eq!(sink.batches(), Vec::<Vec<ExternalIntent>>::new());
        assert!(platform.external_intents_calls() >= 1);

        platform.set_external_intents_failure(false);
        let recovered = magnet_intent(0x0d);
        platform.push_external_intents(vec![recovered.clone()]);
        tokio::time::advance(TICK_INTERVAL).await;
        wait_until(|| sink.batches().len() == 1).await;
        assert_eq!(sink.batches().first(), Some(&vec![recovered]));
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_answers_status_with_controller_unavailable() {
        let platform = FakePlatform::new();
        let core = FakeCore::new(settings(false, false), work(0, 0, 0));
        let controller = spawn_controller(&platform, &core);
        let _ = controller.status().await.expect("status");
        controller.shutdown().await;
        let error = controller.status().await.expect_err("actor stopped");
        assert_eq!(error.code, "mobile_unavailable");
        assert_eq!(
            error.details.get("rule").map(String::as_str),
            Some(RULE_MOBILE_CONTROLLER)
        );
    }
}
