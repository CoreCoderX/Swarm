use std::collections::{BTreeMap, HashSet};
use std::net::SocketAddr;
use std::net::SocketAddrV4;
use std::net::SocketAddrV6;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use anyhow::bail;
use backon::ExponentialBuilder;
use backon::Retryable;
use futures::FutureExt;
use futures::StreamExt;
use futures::future::Either;
use futures::stream::BoxStream;
use futures::stream::FuturesUnordered;
use tracing::Instrument;
use tracing::debug;
use tracing::debug_span;
use tracing::trace;
use tracing::trace_span;
use url::Url;

use crate::tracker_comms_http;
use crate::tracker_comms_udp;
use crate::tracker_comms_udp::UdpTrackerClient;
use librqbit_core::hash_id::Id20;

/// Last known announce state of one tracker URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackerAnnounceState {
    /// The tracker was not contacted because the active privacy policy
    /// disables its transport (for example UDP while a proxy is configured).
    Disabled,
    /// An announce is in flight.
    Announcing,
    /// The most recent announce succeeded.
    Working,
    /// The most recent announce failed.
    Error,
}

/// Snapshot of one tracker's announce status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackerStatus {
    /// Tracker URL as configured.
    pub url: String,
    /// Current announce state.
    pub state: TrackerAnnounceState,
    /// Stable, sanitized explanation for disabled/error states.
    pub message: Option<String>,
    /// Epoch milliseconds when the state last changed.
    pub updated_at_ms: u64,
}

/// Shared per-torrent tracker status map updated by announce monitors.
#[derive(Debug, Clone, Default)]
pub struct TrackerStatusStore {
    entries: Arc<parking_lot::RwLock<BTreeMap<String, TrackerStatus>>>,
}

impl TrackerStatusStore {
    /// Creates an empty status store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a state transition for one tracker URL.
    pub fn set(&self, url: &str, state: TrackerAnnounceState, message: Option<String>) {
        let mut entries = self.entries.write();
        entries.insert(
            url.to_owned(),
            TrackerStatus {
                url: url.to_owned(),
                state,
                message: message.map(|value| sanitize_message(value.as_bytes())),
                updated_at_ms: now_ms(),
            },
        );
    }

    /// Returns statuses in tracker URL order.
    pub fn snapshot(&self) -> Vec<TrackerStatus> {
        self.entries.read().values().cloned().collect()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn sanitize_message(raw: &[u8]) -> String {
    let raw = String::from_utf8_lossy(raw);
    let mut out = String::new();
    for ch in raw.chars() {
        let ch = if ch.is_control() { ' ' } else { ch };
        if out.chars().count() >= 240 {
            break;
        }
        out.push(ch);
    }
    out.trim().to_owned()
}

fn summarize_error(error: &anyhow::Error) -> String {
    let text = format!("{error:#}");
    let lower = text.to_ascii_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") {
        "timeout".to_owned()
    } else if lower.starts_with("http_status_")
        || lower.starts_with("tracker_failure")
        || lower.starts_with("invalid_response")
    {
        text
    } else if lower.contains("dns") || lower.contains("lookup") || lower.contains("resolve") {
        "dns_lookup_failed".to_owned()
    } else {
        "request_failed".to_owned()
    }
}

pub struct TrackerComms {
    info_hash: Id20,
    peer_id: Id20,
    stats: Box<dyn TorrentStatsProvider>,
    force_tracker_interval: Option<Duration>,
    tx: Sender,
    // This MUST be set as trackers don't work with 0 port.
    announce_port: u16,
    reqwest_client: reqwest::Client,
    key: u32,
    statuses: TrackerStatusStore,
}

#[derive(Default)]
pub enum TrackerCommsStatsState {
    #[default]
    None,
    Initializing,
    Paused,
    Live,
}

#[derive(Default)]
pub struct TrackerCommsStats {
    pub uploaded_bytes: u64,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub torrent_state: TrackerCommsStatsState,
}

impl TrackerCommsStats {
    pub fn get_left_to_download_bytes(&self) -> u64 {
        let total = self.total_bytes;
        let down = self.downloaded_bytes;
        if total >= down {
            return total - down;
        }
        0
    }

    pub fn is_completed(&self) -> bool {
        self.downloaded_bytes >= self.total_bytes
    }
}

pub trait TorrentStatsProvider: Send + Sync {
    fn get(&self) -> TrackerCommsStats;
}

impl TorrentStatsProvider for () {
    fn get(&self) -> TrackerCommsStats {
        Default::default()
    }
}

type Sender = tokio::sync::mpsc::Sender<SocketAddr>;

enum SupportedTracker {
    Udp(Url),
    Http(Url),
}

impl std::fmt::Debug for SupportedTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SupportedTracker::Udp(u) => std::fmt::Display::fmt(u, f),
            SupportedTracker::Http(u) => std::fmt::Display::fmt(u, f),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum UdpTrackerResolveResult {
    One(SocketAddr),
    Two(SocketAddrV4, SocketAddrV6),
}

async fn udp_tracker_to_socket_addrs(
    host: url::Host<&str>,
    port: u16,
) -> anyhow::Result<UdpTrackerResolveResult> {
    let res = match host {
        url::Host::Domain(name) => {
            // Use the first IPv4 and the first IPv6 addresses only.

            let mut v4: Option<SocketAddrV4> = None;
            let mut v6: Option<SocketAddrV6> = None;
            for addr in tokio::net::lookup_host((name, port))
                .await
                .with_context(|| format!("error looking up hostname {name}"))?
            {
                match (v4, v6, addr) {
                    (None, _, SocketAddr::V4(addr)) => v4 = Some(addr),
                    (_, None, SocketAddr::V6(addr)) => v6 = Some(addr),
                    _ => continue,
                }
            }
            let res = match (v4, v6) {
                (Some(v4), Some(v6)) => UdpTrackerResolveResult::Two(v4, v6),
                (Some(v4), None) => UdpTrackerResolveResult::One(v4.into()),
                (None, Some(v6)) => UdpTrackerResolveResult::One(v6.into()),
                _ => anyhow::bail!("zero addresses returned looking up {name}"),
            };
            trace!(?res, "resolved");
            res
        }
        url::Host::Ipv4(addr) => UdpTrackerResolveResult::One((addr, port).into()),
        url::Host::Ipv6(addr) => UdpTrackerResolveResult::One((addr, port).into()),
    };
    Ok(res)
}

impl TrackerComms {
    // TODO: fix too many args
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        info_hash: Id20,
        peer_id: Id20,
        trackers: HashSet<Url>,
        stats: Box<dyn TorrentStatsProvider>,
        force_interval: Option<Duration>,
        announce_port: u16,
        reqwest_client: reqwest::Client,
        statuses: TrackerStatusStore,
        udp_client: Option<UdpTrackerClient>,
    ) -> Option<BoxStream<'static, SocketAddr>> {
        let mut runnable = Vec::new();
        for tracker in trackers {
            let url = tracker.to_string();
            match tracker.scheme() {
                "http" | "https" => {
                    statuses.set(&url, TrackerAnnounceState::Announcing, None);
                    runnable.push(SupportedTracker::Http(tracker));
                }
                "udp" => {
                    if udp_client.is_some() {
                        statuses.set(&url, TrackerAnnounceState::Announcing, None);
                        runnable.push(SupportedTracker::Udp(tracker));
                    } else {
                        // A SOCKS proxy cannot carry UDP tracker announces.
                        // Record the fail-closed state without resolving DNS or
                        // touching a socket.
                        statuses.set(
                            &url,
                            TrackerAnnounceState::Disabled,
                            Some("disabled_for_proxy".to_owned()),
                        );
                    }
                }
                _ => {
                    debug!("unsupported tracker URL: {}", tracker);
                }
            }
        }
        if runnable.is_empty() {
            debug!(?info_hash, "no runnable trackers");
            return None;
        }

        tracing::trace!(?runnable);

        let (tx, mut rx) = tokio::sync::mpsc::channel::<SocketAddr>(16);

        let s = async_stream::stream! {
            use futures::StreamExt;
            let comms = Arc::new(Self {
                info_hash,
                peer_id,
                stats,
                force_tracker_interval: force_interval,
                tx,
                announce_port,
                reqwest_client,
                key: rand::random(),
                statuses,
            });
            let mut futures = FuturesUnordered::new();
            for tracker in runnable {
                futures.push(comms.add_tracker(tracker, udp_client.as_ref()))
            }
            while !(futures.is_empty()) {
                tokio::select! {
                    addr = rx.recv() => {
                        if let Some(addr) = addr {
                            yield addr;
                        }
                    }
                    e = futures.next(), if !futures.is_empty() => {
                        if let Some(Err(e)) = e {
                            debug!("error: {e}");
                        }
                    }
                }
            }
        };

        Some(s.boxed())
    }

    fn add_tracker(
        &self,
        url: SupportedTracker,
        client: Option<&UdpTrackerClient>,
    ) -> Either<
        impl std::future::Future<Output = anyhow::Result<()>> + '_ + Send,
        impl std::future::Future<Output = anyhow::Result<()>> + '_ + Send,
    > {
        let info_hash = self.info_hash;
        match url {
            SupportedTracker::Udp(url) => {
                let span = debug_span!(parent: None, "udp_tracker", tracker = %url, info_hash = ?info_hash);
                self.task_single_tracker_monitor_udp(url, client.cloned())
                    .instrument(span)
                    .right_future()
            }
            SupportedTracker::Http(url) => {
                let span = debug_span!(
                    parent: None,
                    "http_tracker",
                    tracker = %url,
                    info_hash = ?info_hash
                );
                self.task_single_tracker_monitor_http(url)
                    .instrument(span)
                    .left_future()
            }
        }
    }

    async fn task_single_tracker_monitor_http(&self, tracker_url: Url) -> anyhow::Result<()> {
        trace!(url=%tracker_url, "starting monitor");
        let mut event = Some(tracker_comms_http::TrackerRequestEvent::Started);

        loop {
            let interval = (|| async {
                self.statuses.set(
                    tracker_url.as_str(),
                    TrackerAnnounceState::Announcing,
                    None,
                );
                self.tracker_one_request_http(&tracker_url, event).await
            })
            .retry(
                ExponentialBuilder::new()
                    .without_max_times()
                    .with_jitter()
                    .with_factor(2.)
                    .with_min_delay(Duration::from_secs(10))
                    .with_max_delay(Duration::from_secs(600)),
            )
            .notify(|err, retry_in| {
                let message = summarize_error(err);
                self.statuses.set(
                    tracker_url.as_str(),
                    TrackerAnnounceState::Error,
                    Some(message.clone()),
                );
                debug!(?retry_in, status = %message, "error calling tracker: {err:#}");
            })
            .await
            .context("this shouldn't fail")?;

            event = None;
            let interval = self.force_tracker_interval.unwrap_or(interval);
            debug!("sleeping for {:?} after calling tracker", interval);
            tokio::time::sleep(interval).await;
        }
    }

    async fn tracker_one_request_http(
        &self,
        tracker_url: &Url,
        event: Option<tracker_comms_http::TrackerRequestEvent>,
    ) -> anyhow::Result<Duration> {
        let stats = self.stats.get();
        let request = tracker_comms_http::TrackerRequest {
            info_hash: &self.info_hash,
            peer_id: &self.peer_id,
            port: self.announce_port,
            uploaded: stats.uploaded_bytes,
            downloaded: stats.downloaded_bytes,
            left: stats.get_left_to_download_bytes(),
            compact: true,
            no_peer_id: false,
            event,
            ip: None,
            numwant: None,
            key: Some(self.key),
            trackerid: None,
        };

        let mut url = tracker_url.clone();

        let mut queries = request.as_querystring();
        if let Some(url_query) = url.query() {
            queries.push_str(&format!("&{}", url_query));
        }
        url.set_query(Some(&queries));

        let response: reqwest::Response = self.reqwest_client.get(url).send().await?;
        if !response.status().is_success() {
            anyhow::bail!("http_status_{}", response.status().as_u16());
        }
        let bytes = response.bytes().await?;
        if let Ok((error, _)) =
            bencode::from_bytes_with_rest::<tracker_comms_http::TrackerError>(&bytes)
        {
            anyhow::bail!(
                "tracker_failure: {}",
                sanitize_message(error.failure_reason.as_ref())
            )
        };
        let response = bencode::from_bytes_with_rest::<tracker_comms_http::TrackerResponse>(&bytes)
            .map_err(|e| {
                tracing::trace!("error deserializing TrackerResponse: {e:#}");
                e.into_kind()
            })
            .map_err(|_| anyhow::anyhow!("invalid_response"))?
            .0;

        for peer in response.iter_peers() {
            self.tx.send(peer).await?;
        }
        self.statuses.set(
            tracker_url.as_str(),
            TrackerAnnounceState::Working,
            None,
        );
        Ok(Duration::from_secs(
            response.min_interval.unwrap_or(response.interval),
        ))
    }
    async fn task_single_tracker_monitor_udp(
        &self,
        url: Url,
        client: Option<UdpTrackerClient>,
    ) -> anyhow::Result<()> {
        if url.scheme() != "udp" {
            bail!("expected UDP scheme in {}", url);
        }
        let Some(client) = client else {
            self.statuses.set(
                url.as_str(),
                TrackerAnnounceState::Disabled,
                Some("disabled_for_proxy".to_owned()),
            );
            return Ok(());
        };
        let (host, port) = (
            url.host().context("missing host")?,
            url.port().context("missing port")?,
        );
        let status_url = url.as_str().to_owned();

        let mut sleep_interval: Option<Duration> = None;
        let mut prev_addrs: Option<UdpTrackerResolveResult> = None;
        loop {
            if let Some(i) = sleep_interval {
                trace!(interval=?sleep_interval, "sleeping");
                tokio::time::sleep(i).await;
            }
            self.statuses
                .set(&status_url, TrackerAnnounceState::Announcing, None);

            // This should retry forever until the addrs are resolved.
            let addrs = (async || {
                udp_tracker_to_socket_addrs(host.clone(), port)
                    .instrument(trace_span!("resolve", ?host))
                    .await
                    .or_else(|err| prev_addrs.ok_or(err))
            })
            .retry(
                ExponentialBuilder::new()
                    .without_max_times()
                    .with_max_delay(Duration::from_secs(60))
                    .with_jitter(),
            )
            .notify(|err, retry| {
                self.statuses.set(
                    &status_url,
                    TrackerAnnounceState::Error,
                    Some("dns_lookup_failed".to_owned()),
                );
                debug!(retry_in=?retry, "error resolving tracker: {err:#}");
            })
            .await
            .context("this shouldn't happen: failed resolving tracker addrs")?;

            prev_addrs = Some(addrs);

            match addrs {
                UdpTrackerResolveResult::One(addr) => {
                    match self
                        .tracker_one_request_udp(addr, &client)
                        .instrument(trace_span!("udp request", ?addr))
                        .await
                    {
                        Ok(sleep) => {
                            self.statuses.set(
                                &status_url,
                                TrackerAnnounceState::Working,
                                None,
                            );
                            sleep_interval = Some(sleep);
                        }
                        Err(error) => {
                            let message = summarize_error(&error);
                            self.statuses.set(
                                &status_url,
                                TrackerAnnounceState::Error,
                                Some(message),
                            );
                            sleep_interval = Some(sleep_interval.unwrap_or(Duration::from_secs(60)))
                        }
                    }
                }
                UdpTrackerResolveResult::Two(v4, v6) => {
                    let (r4, r6) = tokio::join!(
                        self.tracker_one_request_udp(v4.into(), &client)
                            .instrument(trace_span!("udp request", addr=?v4)),
                        self.tracker_one_request_udp(v6.into(), &client)
                            .instrument(trace_span!("udp request", addr=?v6))
                    );
                    match (&r4, &r6) {
                        (Ok(_), _) | (_, Ok(_)) => {
                            self.statuses.set(
                                &status_url,
                                TrackerAnnounceState::Working,
                                None,
                            );
                        }
                        (Err(error), _) => {
                            let message = summarize_error(error);
                            self.statuses.set(
                                &status_url,
                                TrackerAnnounceState::Error,
                                Some(message),
                            );
                        }
                    }
                    sleep_interval = Some(
                        r4.or(r6)
                            .ok()
                            .or(sleep_interval)
                            .unwrap_or(Duration::from_secs(60)),
                    )
                }
            }
        }
    }
    async fn tracker_one_request_udp(
        &self,
        addr: SocketAddr,
        client: &UdpTrackerClient,
    ) -> anyhow::Result<Duration> {
        use tracker_comms_udp::*;

        let stats = self.stats.get();
        let request = AnnounceFields {
            info_hash: self.info_hash,
            peer_id: self.peer_id,
            downloaded: stats.downloaded_bytes,
            left: stats.get_left_to_download_bytes(),
            uploaded: stats.uploaded_bytes,
            event: match stats.torrent_state {
                TrackerCommsStatsState::None => EVENT_NONE,
                TrackerCommsStatsState::Initializing => EVENT_STARTED,
                TrackerCommsStatsState::Paused => EVENT_STOPPED,
                TrackerCommsStatsState::Live => {
                    if stats.is_completed() {
                        EVENT_COMPLETED
                    } else {
                        EVENT_STARTED
                    }
                }
            },
            key: self.key,
            port: self.announce_port,
        };

        match client.announce(addr, request).await {
            Ok(response) => {
                trace!(len = response.addrs.len(), "received announce response");
                for addr in response.addrs {
                    self.tx.send(addr).await.context("rx closed")?;
                }
                let sleep = response.interval.max(5);
                let sleep = Duration::from_secs(sleep as u64);
                Ok(sleep)
            }
            Err(e) => {
                debug!(?addr, "error reading announce response: {e:#}");
                Err(e)
            }
        }
    }
}
