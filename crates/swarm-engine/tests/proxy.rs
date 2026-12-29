//! Proxy fail-closed behavior: with a SOCKS5 proxy configured, every
//! outbound flow goes through it and every transport that cannot be proxied is
//! disabled before any socket or DNS lookup happens.

#![cfg(feature = "testing")]

mod common;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{WAIT, start_engine, u32_from};
use librqbit::{ConnectionOptions, DhtSessionConfig, ListenerOptions, Session, SessionOptions};
use swarm_domain::Rate;
use swarm_engine::testing::{
    KIB, TestSeeder, TestServer, TestingError, create_torrent_bytes, wait_for_completion,
    wait_for_pattern_file, write_pattern_file,
};
use swarm_engine::{
    AddOptions, EngineConfig, ListenMode, PeerConnectionKind, PeerState, RateLimits, TorrentEngine,
    TorrentSource, TrackerAnnounceState,
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

/// Domains under this suffix only resolve inside the test proxy, so any direct
/// DNS lookup or connection attempt fails instead of silently succeeding.
const PROXY_ONLY_SUFFIX: &str = ".swarm.invalid";

fn proxied_config(download_root: &Path, proxy_url: &str) -> EngineConfig {
    let mut config = EngineConfig::new(download_root);
    config.listen_addr = SocketAddr::from(([127, 0, 0, 1], 0));
    config.listen_mode = ListenMode::TcpAndUtp;
    config.enable_dht = true;
    config.enable_trackers = true;
    config.enable_local_discovery = true;
    config.enable_upnp = true;
    config.proxy_url = Some(proxy_url.to_owned());
    config
}

/// Polls `check` until it returns `Some`, or panics with `label` after `WAIT`.
async fn wait_until<T, F>(label: &'static str, mut check: F) -> T
where
    F: FnMut() -> Option<T>,
{
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

enum ProxyHost {
    Ip(IpAddr),
    Domain(String),
}

fn record_request(log: &Mutex<Vec<String>>, entry: String) {
    if let Ok(mut guard) = log.lock() {
        guard.push(entry);
    }
}

/// Minimal unauthenticated SOCKS5 CONNECT proxy for loopback tests.
struct Socks5Proxy {
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Socks5Proxy {
    async fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let addr = listener.local_addr()?;
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&requests);
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _peer)) = listener.accept().await else {
                    break;
                };
                let log = Arc::clone(&log);
                tokio::spawn(async move {
                    let _ = serve_socks_client(stream, log).await;
                });
            }
        });
        Ok(Self {
            addr,
            requests,
            task,
        })
    }

    fn url(&self) -> String {
        format!("socks5h://{}", self.addr)
    }

    fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

impl Drop for Socks5Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn read_proxy_host(stream: &mut TcpStream, atyp: u8) -> std::io::Result<Option<ProxyHost>> {
    match atyp {
        0x01 => {
            let mut octets = [0_u8; 4];
            stream.read_exact(&mut octets).await?;
            Ok(Some(ProxyHost::Ip(IpAddr::V4(Ipv4Addr::from(octets)))))
        }
        0x03 => {
            let length = stream.read_u8().await?;
            let mut name = vec![0_u8; usize::from(length)];
            stream.read_exact(&mut name).await?;
            String::from_utf8(name)
                .map(|name| Some(ProxyHost::Domain(name)))
                .map_err(std::io::Error::other)
        }
        0x04 => {
            let mut octets = [0_u8; 16];
            stream.read_exact(&mut octets).await?;
            Ok(Some(ProxyHost::Ip(IpAddr::V6(Ipv6Addr::from(octets)))))
        }
        _ => Ok(None),
    }
}

async fn resolve_proxy_target(host: &ProxyHost, port: u16) -> std::io::Result<Option<SocketAddr>> {
    match host {
        ProxyHost::Ip(ip) => Ok(Some(SocketAddr::new(*ip, port))),
        ProxyHost::Domain(name) if name.ends_with(PROXY_ONLY_SUFFIX) => {
            Ok(Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)))
        }
        ProxyHost::Domain(name) => Ok(tokio::net::lookup_host((name.as_str(), port)).await?.next()),
    }
}

async fn serve_socks_client(
    mut stream: TcpStream,
    log: Arc<Mutex<Vec<String>>>,
) -> std::io::Result<()> {
    let mut greeting = [0_u8; 2];
    stream.read_exact(&mut greeting).await?;
    let [version, method_count] = greeting;
    if version != 5 {
        return Ok(());
    }
    let mut methods = vec![0_u8; usize::from(method_count)];
    stream.read_exact(&mut methods).await?;
    // No authentication.
    stream.write_all(&[5, 0]).await?;

    let mut header = [0_u8; 4];
    stream.read_exact(&mut header).await?;
    let [version, command, _reserved, atyp] = header;
    let host = read_proxy_host(&mut stream, atyp).await?;
    let mut port_bytes = [0_u8; 2];
    stream.read_exact(&mut port_bytes).await?;
    let [port_hi, port_lo] = port_bytes;
    let port = u16::from_be_bytes([port_hi, port_lo]);

    let Some(host) = host else {
        stream.write_all(&[5, 8, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Ok(());
    };
    if version != 5 || command != 1 {
        stream.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Ok(());
    }

    let (label, host_text) = match &host {
        ProxyHost::Ip(ip) => ("ip", ip.to_string()),
        ProxyHost::Domain(name) => ("domain", name.clone()),
    };
    record_request(&log, format!("{label}:{host_text}:{port}"));

    let Some(target) = resolve_proxy_target(&host, port).await? else {
        stream.write_all(&[5, 4, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Ok(());
    };
    let Ok(mut upstream) = TcpStream::connect(target).await else {
        stream.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Ok(());
    };
    stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    let _ = tokio::io::copy_bidirectional(&mut stream, &mut upstream).await;
    Ok(())
}

/// Runs a UDP socket that only counts received datagrams, standing in for a
/// UDP tracker that must never be contacted while a proxy is configured.
fn spawn_udp_trap() -> std::io::Result<(u16, Arc<AtomicUsize>, tokio::task::JoinHandle<()>)> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    socket.set_nonblocking(true)?;
    let port = socket.local_addr()?.port();
    let socket = UdpSocket::from_std(socket)?;
    let packets = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&packets);
    let task = tokio::spawn(async move {
        let mut buffer = [0_u8; 2_048];
        while let Ok((_size, _peer)) = socket.recv_from(&mut buffer).await {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    });
    Ok((port, packets, task))
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn proxy_fails_closed_and_routes_tracker_and_peer_traffic() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed");
    let file_name = "proxied.bin";
    let file_len = 256 * KIB;
    let seed = 4_242_u64;
    write_pattern_file(&seed_dir.join(file_name), file_len, seed)?;

    let mut server = TestServer::start().await?;
    let tracker_url = format!(
        "http://tracker.swarm.invalid:{}/announce/proxied",
        server.port()
    );
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![tracker_url.clone()],
        u32_from(64 * KIB),
    )
    .await?;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    let seeder_addr = seeder.listen_addr();
    server.set_peers(&TestServer::tracker_route("proxied"), vec![seeder_addr])?;

    let (udp_port, udp_packets, udp_task) =
        spawn_udp_trap().map_err(|source| TestingError::Io {
            operation: "spawn UDP trap",
            source,
        })?;
    let udp_url = format!("udp://127.0.0.1:{udp_port}/announce");

    let proxy = Socks5Proxy::start().await.expect("SOCKS5 test proxy binds");
    let download_root = workspace.path().join("downloads");
    let engine = start_engine(proxied_config(&download_root, &proxy.url())).await;

    // The listener, uTP, UPnP, DHT, and LSD are disabled before the session
    // starts, regardless of the requested config.
    assert!(
        engine.listen_addr().is_none(),
        "proxy mode must not bind a peer listener"
    );

    let added = engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions {
                trackers: vec![udp_url.clone()],
                // Slow the transfer enough to observe the live SOCKS peer.
                rate_limits: RateLimits::new(Rate::new(64 * KIB), Rate::ZERO),
                ..AddOptions::default()
            },
        )
        .await
        .expect("add torrent through proxy");
    let info_hash = added.info_hash;
    assert_eq!(info_hash, torrent.info_hash);

    let socks_peer = wait_until("live SOCKS peer", || {
        let peers = engine.peers(info_hash).ok()?;
        peers.into_iter().find(|peer| {
            peer.state == PeerState::Live && peer.connection == Some(PeerConnectionKind::Socks)
        })
    })
    .await;
    assert_eq!(socks_peer.address, seeder_addr.to_string());
    assert!(!socks_peer.incoming, "outbound peer connection");

    wait_for_completion(&engine, info_hash, WAIT, "proxied download").await?;
    wait_for_pattern_file(
        &added.output_folder.join(file_name),
        file_len,
        seed,
        WAIT,
        "proxied file content",
    )
    .await?;

    let statuses = wait_until("tracker statuses under proxy", || {
        let statuses = engine.tracker_statuses(info_hash).ok()?;
        let http = statuses
            .iter()
            .find(|status| status.url == tracker_url)
            .cloned()?;
        let udp = statuses
            .iter()
            .find(|status| status.url == udp_url)
            .cloned()?;
        if http.state == TrackerAnnounceState::Working
            && udp.state == TrackerAnnounceState::Disabled
        {
            return Some((http, udp));
        }
        None
    })
    .await;
    assert_eq!(statuses.0.state, TrackerAnnounceState::Working);
    assert_eq!(statuses.0.message, None);
    assert_eq!(statuses.1.state, TrackerAnnounceState::Disabled);
    assert_eq!(statuses.1.message.as_deref(), Some("disabled_for_proxy"));
    assert!(
        server.announce_count(&TestServer::tracker_route("proxied"))? > 0,
        "the HTTP tracker received the proxied announce"
    );

    // Give any accidental UDP tracker activity time to arrive before checking.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        udp_packets.load(Ordering::SeqCst),
        0,
        "UDP tracker must not receive any datagram while proxied"
    );

    // Every observed outbound connection went through the proxy. The tracker
    // hostname is only resolvable by the proxy, proving SOCKS5H proxy-side DNS.
    let requests = proxy.requests();
    let tracker_target = format!("domain:tracker.swarm.invalid:{}", server.port());
    assert!(
        requests.iter().any(|entry| entry == &tracker_target),
        "HTTP tracker announce must reach the proxy with its hostname: {requests:?}"
    );
    let peer_target = format!("ip:{}:{}", seeder_addr.ip(), seeder_addr.port());
    assert!(
        requests.iter().any(|entry| entry == &peer_target),
        "peer connection must reach the proxy: {requests:?}"
    );

    engine.shutdown().await.expect("shutdown");
    seeder.stop().await;
    server.stop().await;
    udp_task.abort();
    drop(proxy);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn torrent_url_fetch_uses_the_socks_proxy() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed");
    write_pattern_file(&seed_dir.join("small.bin"), 64 * KIB, 77)?;
    let mut server = TestServer::start().await?;
    let torrent = create_torrent_bytes(
        &seed_dir.join("small.bin"),
        None,
        vec![format!(
            "http://tracker.swarm.invalid:{}/announce/url-fetch",
            server.port()
        )],
        u32_from(32 * KIB),
    )
    .await?;
    server.set_file("/url-fetch.torrent", torrent.bytes.to_vec())?;

    let proxy = Socks5Proxy::start().await.expect("SOCKS5 test proxy binds");
    let download_root = workspace.path().join("downloads");
    let engine = start_engine(proxied_config(&download_root, &proxy.url())).await;
    assert!(engine.listen_addr().is_none());

    let url = format!(
        "http://tourl.swarm.invalid:{}/url-fetch.torrent",
        server.port()
    );
    let added = engine
        .add(
            TorrentSource::Url(url),
            AddOptions {
                paused: true,
                ..AddOptions::default()
            },
        )
        .await
        .expect("torrent URL fetch through proxy");
    assert_eq!(added.info_hash, torrent.info_hash);
    assert_eq!(added.name, "small.bin");

    let requests = proxy.requests();
    let expected = format!("domain:tourl.swarm.invalid:{}", server.port());
    assert!(
        requests.iter().any(|entry| entry == &expected),
        "metadata fetch must reach the proxy with its hostname: {requests:?}"
    );

    engine.shutdown().await.expect("shutdown");
    server.stop().await;
    drop(proxy);
    Ok(())
}

#[tokio::test]
async fn backend_session_refuses_proxy_with_unproxiable_transports() {
    let workspace = TempDir::new().expect("temp workspace");
    let root = workspace.path().to_path_buf();
    let proxy = || ConnectionOptions {
        proxy_url: Some("socks5h://127.0.0.1:1080".to_owned()),
        ..Default::default()
    };

    // Local service discovery left enabled.
    let mut lsd = SessionOptions {
        connect: Some(proxy()),
        dht: None,
        ..Default::default()
    };
    lsd.disable_local_service_discovery = false;
    let Err(error) = Session::new_with_opts(root.clone(), lsd).await else {
        panic!("LSD with proxy must fail");
    };
    assert!(
        error.to_string().contains("local service discovery"),
        "unexpected error: {error}"
    );

    // Incoming peer listener configured.
    let listener = SessionOptions {
        connect: Some(proxy()),
        dht: None,
        disable_local_service_discovery: true,
        listen: Some(ListenerOptions::default()),
        ..Default::default()
    };
    let Err(error) = Session::new_with_opts(root.clone(), listener).await else {
        panic!("listener with proxy must fail");
    };
    assert!(
        error.to_string().contains("incoming peer listener"),
        "unexpected error: {error}"
    );

    // DHT configured.
    let dht = SessionOptions {
        connect: Some(proxy()),
        dht: Some(DhtSessionConfig::default()),
        disable_local_service_discovery: true,
        ..Default::default()
    };
    let Err(error) = Session::new_with_opts(root, dht).await else {
        panic!("DHT with proxy must fail");
    };
    assert!(
        error.to_string().contains("DHT"),
        "unexpected error: {error}"
    );
}
