//! Throwaway T0.4 spike: loopback HTTP Range server and harness host.
//!
//! Serves generated test media over single-range HTTP requests, hands out the
//! browser harness under an unguessable token prefix, and collects harness
//! results as JSON files. It is not the production stream server (T5.1) and
//! is not part of the Cargo workspace.

use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HARNESS_HTML: &str = include_str!("../../harness/harness.html");
const HARNESS_JS: &str = include_str!("../../harness/harness.js");
const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const COPY_BUFFER_BYTES: usize = 64 * 1024;

struct Config {
    root: PathBuf,
    out: PathBuf,
    token: String,
}

#[derive(Debug, PartialEq, Eq)]
enum RangeResult {
    Partial(u64, u64),
    Unsatisfiable,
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
    let (mut root, mut out, mut port, mut token) = (None, None, 47821_u16, None);
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => root = args.next().map(PathBuf::from),
            "--out" => out = args.next().map(PathBuf::from),
            "--port" => {
                let value = args.next().ok_or("--port needs a value")?;
                port = value
                    .parse::<u16>()
                    .map_err(|err| format!("bad --port: {err}"))?;
            }
            "--token" => token = args.next(),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    let root = root.ok_or("--root is required")?;
    let out = out.ok_or("--out is required")?;
    let token = token.unwrap_or_else(make_token);
    if !is_hex_token(&token) {
        return Err("--token must be 1-64 ASCII alphanumeric characters".to_string());
    }
    fs::create_dir_all(out.join("results")).map_err(|err| format!("create out dir: {err}"))?;
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|err| format!("bind: {err}"))?;
    let addr = listener
        .local_addr()
        .map_err(|err| format!("local_addr: {err}"))?;
    let config = Arc::new(Config { root, out, token });
    println!(
        "listening http://{addr}/{}/harness.html?label=webview2",
        config.token
    );
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let config = Arc::clone(&config);
                std::thread::spawn(move || {
                    if let Err(err) = handle_connection(stream, &config, addr.port()) {
                        eprintln!("connection error: {err}");
                    }
                });
            }
            Err(err) => eprintln!("accept error: {err}"),
        }
    }
    Ok(())
}

fn make_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let mut state = nanos ^ (u64::from(std::process::id()) << 32) ^ 0x9e37_79b9_7f4a_7c15;
    let mut token = String::with_capacity(16);
    for _ in 0..2 {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        token.push_str(&format!("{z:016x}"));
    }
    token
}

fn is_hex_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 64 && token.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn handle_connection(mut stream: TcpStream, config: &Config, port: u16) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(Duration::from_secs(20)))?;
    let reader_stream = stream.try_clone()?;
    let mut reader = BufReader::new(reader_stream);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next())
    else {
        return respond_text(&mut stream, "400 Bad Request", "bad request\n");
    };
    if !version.starts_with("HTTP/1.") {
        return respond_text(&mut stream, "400 Bad Request", "bad request\n");
    }

    let mut header_bytes = 0_usize;
    let mut host = String::new();
    let mut range_header: Option<String> = None;
    let mut content_length = 0_usize;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line)?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        header_bytes += read;
        if header_bytes > MAX_HEADER_BYTES {
            return respond_text(
                &mut stream,
                "431 Request Header Fields Too Large",
                "headers\n",
            );
        }
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            if name == "host" {
                host = value.to_ascii_lowercase();
            } else if name == "range" {
                range_header = Some(value.to_string());
            } else if name == "content-length" {
                content_length = value.parse::<usize>().map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid Content-Length")
                })?;
            }
        }
    }

    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return respond_text(&mut stream, "403 Forbidden", "forbidden\n");
    }

    let mut body = Vec::new();
    if method == "POST" {
        if content_length > MAX_BODY_BYTES {
            return respond_text(&mut stream, "413 Payload Too Large", "too large\n");
        }
        body.resize(content_length, 0);
        reader.read_exact(&mut body)?;
    }

    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let prefix = format!("/{}/", config.token);
    let Some(route) = path.strip_prefix(&prefix) else {
        return respond_text(&mut stream, "404 Not Found", "not found\n");
    };

    match (method, route) {
        ("GET" | "HEAD", "harness.html") => {
            println!("{method} harness.html -> 200");
            respond_bytes(
                &mut stream,
                "200 OK",
                &[("Content-Type", "text/html; charset=utf-8")],
                HARNESS_HTML.as_bytes(),
                method == "HEAD",
            )
        }
        ("GET" | "HEAD", "harness.js") => {
            println!("{method} harness.js -> 200");
            respond_bytes(
                &mut stream,
                "200 OK",
                &[("Content-Type", "text/javascript; charset=utf-8")],
                HARNESS_JS.as_bytes(),
                method == "HEAD",
            )
        }
        ("GET" | "HEAD", "matrix.json" | "api/matrix") => {
            let path = config.root.join("matrix.json");
            println!("{method} matrix.json -> serve");
            serve_file(
                &mut stream,
                &path,
                "application/json",
                None,
                method == "HEAD",
            )
        }
        ("POST", "api/results") => {
            let Some(label) = query.strip_prefix("label=") else {
                return respond_text(&mut stream, "400 Bad Request", "missing label\n");
            };
            if !is_valid_label(label) {
                return respond_text(&mut stream, "400 Bad Request", "bad label\n");
            }
            let dest = config.out.join("results").join(format!("{label}.json"));
            fs::write(&dest, &body)?;
            println!("POST results {label} -> 204 ({} bytes)", body.len());
            respond_bytes(&mut stream, "204 No Content", &[], &[], false)
        }
        ("GET" | "HEAD", route) if route.starts_with("media/") || route.starts_with("subs/") => {
            let name = route
                .strip_prefix("media/")
                .or_else(|| route.strip_prefix("subs/"))
                .unwrap_or_default();
            if !is_valid_name(name) {
                return respond_text(&mut stream, "400 Bad Request", "bad name\n");
            }
            let path = config.root.join(route);
            let content_type = content_type_for(name);
            println!("{method} {route} -> serve");
            serve_file(
                &mut stream,
                &path,
                content_type,
                range_header.as_deref(),
                method == "HEAD",
            )
        }
        _ => respond_text(&mut stream, "404 Not Found", "not found\n"),
    }
}

fn is_valid_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 40
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn content_type_for(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("mp4") => "video/mp4",
        Some("mkv") => "video/x-matroska",
        Some("webm") => "video/webm",
        Some("vtt") => "text/vtt; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn parse_range(header: &str, size: u64) -> RangeResult {
    let Some(spec) = header.trim().strip_prefix("bytes=") else {
        return RangeResult::Unsatisfiable;
    };
    if spec.contains(',') {
        return RangeResult::Unsatisfiable;
    }
    let Some((start_text, end_text)) = spec.split_once('-') else {
        return RangeResult::Unsatisfiable;
    };
    if size == 0 {
        return RangeResult::Unsatisfiable;
    }
    if start_text.is_empty() {
        let Ok(suffix) = end_text.parse::<u64>() else {
            return RangeResult::Unsatisfiable;
        };
        if suffix == 0 {
            return RangeResult::Unsatisfiable;
        }
        let start = size.saturating_sub(suffix);
        return RangeResult::Partial(start, size - 1);
    }
    let Ok(start) = start_text.parse::<u64>() else {
        return RangeResult::Unsatisfiable;
    };
    if start >= size {
        return RangeResult::Unsatisfiable;
    }
    let end = if end_text.is_empty() {
        size - 1
    } else {
        let Ok(end) = end_text.parse::<u64>() else {
            return RangeResult::Unsatisfiable;
        };
        if end < start {
            return RangeResult::Unsatisfiable;
        }
        end.min(size - 1)
    };
    RangeResult::Partial(start, end)
}

fn serve_file(
    stream: &mut TcpStream,
    path: &Path,
    content_type: &str,
    range: Option<&str>,
    head_only: bool,
) -> io::Result<()> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(_) => return respond_text(stream, "404 Not Found", "not found\n"),
    };
    let size = file.metadata()?.len();
    let (status, start, length, content_range) = match range {
        None => ("200 OK", 0, size, None),
        Some(value) => match parse_range(value, size) {
            RangeResult::Partial(start, end) => (
                "206 Partial Content",
                start,
                end - start + 1,
                Some(format!("bytes {start}-{end}/{size}")),
            ),
            RangeResult::Unsatisfiable => {
                let headers = vec![
                    ("Content-Range".to_string(), format!("bytes */{size}")),
                    ("Accept-Ranges".to_string(), "bytes".to_string()),
                ];
                write_headers(stream, "416 Range Not Satisfiable", &headers)?;
                return Ok(());
            }
        },
    };
    let mut headers = vec![
        ("Content-Type".to_string(), content_type.to_string()),
        ("Content-Length".to_string(), length.to_string()),
        ("Accept-Ranges".to_string(), "bytes".to_string()),
        ("Cache-Control".to_string(), "no-store".to_string()),
    ];
    if let Some(value) = content_range {
        headers.push(("Content-Range".to_string(), value));
    }
    write_headers(stream, status, &headers)?;
    if head_only || length == 0 {
        return Ok(());
    }
    file.seek(SeekFrom::Start(start))?;
    let mut remaining = length;
    let mut buffer = vec![0_u8; COPY_BUFFER_BYTES];
    while remaining > 0 {
        let want = if remaining < buffer.len() as u64 {
            remaining as usize
        } else {
            buffer.len()
        };
        let read = file.read(&mut buffer[..want])?;
        if read == 0 {
            break;
        }
        if stream.write_all(&buffer[..read]).is_err() {
            break;
        }
        remaining -= read as u64;
    }
    Ok(())
}

fn write_headers(
    stream: &mut TcpStream,
    status: &str,
    headers: &[(String, String)],
) -> io::Result<()> {
    let mut head = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes())?;
    stream.flush()
}

fn respond_text(stream: &mut TcpStream, status: &str, text: &str) -> io::Result<()> {
    respond_bytes(
        stream,
        status,
        &[("Content-Type", "text/plain; charset=utf-8")],
        text.as_bytes(),
        false,
    )
}

fn respond_bytes(
    stream: &mut TcpStream,
    status: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    head_only: bool,
) -> io::Result<()> {
    let mut all = headers
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect::<Vec<_>>();
    all.push(("Content-Length".to_string(), body.len().to_string()));
    all.push(("Cache-Control".to_string(), "no-store".to_string()));
    write_headers(stream, status, &all)?;
    if !head_only && !body.is_empty() {
        stream.write_all(body)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_closed_open_and_suffix_ranges() {
        assert_eq!(parse_range("bytes=0-9", 100), RangeResult::Partial(0, 9));
        assert_eq!(parse_range("bytes=10-", 100), RangeResult::Partial(10, 99));
        assert_eq!(parse_range("bytes=-10", 100), RangeResult::Partial(90, 99));
        assert_eq!(parse_range("bytes=-500", 100), RangeResult::Partial(0, 99));
    }

    #[test]
    fn clamps_end_and_rejects_unsatisfiable_ranges() {
        assert_eq!(
            parse_range("bytes=50-500", 100),
            RangeResult::Partial(50, 99)
        );
        assert_eq!(parse_range("bytes=100-", 100), RangeResult::Unsatisfiable);
        assert_eq!(parse_range("bytes=9-2", 100), RangeResult::Unsatisfiable);
        assert_eq!(parse_range("bytes=-0", 100), RangeResult::Unsatisfiable);
        assert_eq!(parse_range("bytes=0-0", 0), RangeResult::Unsatisfiable);
        assert_eq!(
            parse_range("bytes=0-1,4-5", 100),
            RangeResult::Unsatisfiable
        );
        assert_eq!(parse_range("items=0-1", 100), RangeResult::Unsatisfiable);
        assert_eq!(parse_range("bytes=abc", 100), RangeResult::Unsatisfiable);
    }

    #[test]
    fn validates_names_and_labels() {
        assert!(is_valid_name("mp4-h264-aac.mp4"));
        assert!(is_valid_name("en.vtt"));
        assert!(!is_valid_name(""));
        assert!(!is_valid_name("../x.mp4"));
        assert!(!is_valid_name("a/b.mp4"));
        assert!(!is_valid_name(".hidden"));
        assert!(!is_valid_name("a b.mp4"));
        assert!(is_valid_label("android-media3"));
        assert!(!is_valid_label(""));
        assert!(!is_valid_label("a/b"));
        assert!(!is_valid_label("spaces here"));
    }

    #[test]
    fn maps_content_types() {
        assert_eq!(content_type_for("a.mp4"), "video/mp4");
        assert_eq!(content_type_for("a.mkv"), "video/x-matroska");
        assert_eq!(content_type_for("a.webm"), "video/webm");
        assert_eq!(content_type_for("a.vtt"), "text/vtt; charset=utf-8");
        assert_eq!(content_type_for("a.bin"), "application/octet-stream");
    }
}
