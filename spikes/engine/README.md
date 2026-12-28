# Engine evaluation harness (T0.2)

Throwaway spike used to evaluate **librqbit 9.1.0** for the `TorrentEngine` seam.
It is **not shipped**: the crate is its own Cargo workspace (excluded from the root
workspace), `publish = false`, and its findings and verdicts live in
[`docs/adr/0002-engine-evaluation.md`](../../docs/adr/0002-engine-evaluation.md).

## Dependencies

`Cargo.toml` pins the library the production adapter is expected to use:

- `librqbit = "=9.1.0"`, `default-features = false`, features
  `["rust-tls", "http-api-client"]`.
  - `rust-tls` (rustls + `sha1-ring`) is required for the `aarch64-linux-android`
    build; the default `default-tls` feature pulls `openssl-sys` and fails without
    an Android OpenSSL installation.
  - `http-api-client` only exposes the `http_api_types` module (peer/detail types).
    The axum `http-api` server feature is never enabled.
- A direct `reqwest 0.13` (`default-tls`) downloads the Debian ISO and checksums.
- `tokio`, `anyhow`, `bytes`, `sha2`, `serde`, `serde_json`, `tracing`,
  `tracing-subscriber`.

`src/util.rs` contains a small Windows-only `unsafe extern "system"` block around
`K32GetProcessMemoryInfo` and `GetProcessIoCounters` for memory/I/O sampling, with
zero stubs on other platforms. Production crates forbid `unsafe`.

## Scenarios

| Subcommand                                                                     | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                        | Typical time  |
| ------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------- |
| `local <workdir> <report.json>`                                                | Loopback-only scenarios with an in-process HTTP tracker: add via URL, magnet preview + download, pause/resume, per-torrent and runtime global rate limits, file selection (`only_files` / `update_only_files`), blocklist, bind device, IPv6, uTP live/dead-peer behaviour, rarest-first check, streaming read-ahead check, delete keep/with files. Every download is verified.                                                                     | ~60 s         |
| `scale <workdir> <report.json>`                                                | 500 small torrents: generate, add paused, unpause, list timings, working-set/pagefile sampling, stop, restore in a new session, persistence size.                                                                                                                                                                                                                                                                                                   | ~10 s         |
| `persist <workdir> <report.json>`                                              | Spawns hard-killed child processes (`persist-child-*`) to measure fastresume vs full re-hash, forced-kill persistence, and mid-download kill/resume with I/O counters.                                                                                                                                                                                                                                                                              | ~30 s         |
| `public <workdir> <report.json>`                                               | Legal Debian 13.8.0 netinst ISO from `cdimage.debian.org`: fetch `.torrent` + `SHA256SUMS`, magnet `list_only` preview, full magnet download, SHA-256 check, then seed to a second local leecher session (up to 3 attempts). Needs internet.                                                                                                                                                                                                        | 4–10 min      |
| `seed <workdir> <report.json> [starve_connections] [timeout_ms] [max_pending]` | Uses the `public` work directory: restores the seeder from its persistence directory (DHT/trackers off) and seeds the downloaded ISO to a fresh local leecher with the seeder as its only initial peer. Optional silent loopback TCP connections reproduce listener pending-handshake saturation; `max_pending` overrides `ListenerOptions.max_pending_incoming_handshake_checks` (default 256).                                                    | ~10–20 s      |
| `serve <workdir> <report.json> [size_mib] [hold_seconds] [advertise_host]`     | T0.3 hello-torrent host: generates a deterministic `hello.bin` (default 64 MiB), serves the `.torrent` and an in-process HTTP tracker on host loopback, seeds the file, prints `READY`/`STATS` JSON lines and stops on `<workdir>/serve/stop` or after `hold_seconds` (default 600). `advertise_host` (default `10.0.2.2`) is written into the announce URL and peer list so the Android emulator reaches the host loopback through the QEMU alias. | until stopped |

Reports and logs go under `spikes/engine/out/` (gitignored), together with the
working data. Delete `out/` and `target/` when done.

## Build and run

```powershell
cargo build --release --manifest-path spikes/engine/Cargo.toml -j 2
.\spikes\engine\target\release\engine-spike.exe local   spikes\engine\out\work spikes\engine\out\local-report.json
.\spikes\engine\target\release\engine-spike.exe scale   spikes\engine\out\work spikes\engine\out\scale-report.json
.\spikes\engine\target\release\engine-spike.exe persist spikes\engine\out\work spikes\engine\out\persist-report.json
.\spikes\engine\target\release\engine-spike.exe public  spikes\engine\out\work spikes\engine\out\public-report.json
.\spikes\engine\target\release\engine-spike.exe seed    spikes\engine\out\work spikes\engine\out\seed-report.json
.\spikes\engine\target\release\engine-spike.exe serve   spikes\engine\out\work spikes\engine\out\serve-report.json 64 600 10.0.2.2
```

`serve` is the host half of the T0.3 Android hello-torrent run (ADR-0003):
`ready.json` under `out/work/serve/` carries the URL, peer address and SHA-256 of
the generated file, and touching `out/work/serve/stop` ends the hold early and
writes the report.

`public` and `seed` share `out/work/public/`: `public` resets and recreates it,
`seed` restores from it without downloading again. If `out/` does not exist, create
it first (`New-Item -ItemType Directory -Force spikes/engine/out`).

Windows PowerShell notes: native stderr shows up as `NativeCommandError` records;
check `$LASTEXITCODE`. Redirecting stderr with `2>` writes UTF-16LE wrapped at the
console width — convert it with `Get-Content` + `[IO.File]::WriteAllText(..., [Text.UTF8Encoding]::new($false))`
before grepping. The tracing subscriber logs to stderr; set `RUST_LOG` to change
the filter.

## Android cross-compile

`aarch64-linux-android` is not an emulator test; it only proves the engine links
for Android. On Windows with NDK 28.2.13676358 and
`rustup target add aarch64-linux-android`:

```powershell
$ndk = "C:\Users\sivap\AppData\Local\Android\Sdk\ndk\28.2.13676358\toolchains\llvm\prebuilt\windows-x86_64\bin"
$env:CC_aarch64_linux_android = "$ndk\clang.exe"
$env:CXX_aarch64_linux_android = "$ndk\clang++.exe"
$env:AR_aarch64_linux_android = "$ndk\llvm-ar.exe"
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = "$ndk\clang.exe"
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS = "-C link-arg=--target=aarch64-linux-android24"
cargo build --release --target aarch64-linux-android --manifest-path spikes/engine/Cargo.toml -j 2
```

API 24 is the minimum: API 21 links fail on `getifaddrs`, `freeifaddrs`, `stderr`,
and `pwritev`. Tauri 2's minimum Android version is also 7.0 (SDK 24). See
ADR-0002 for the exact binary hash and sizes.

## Results

Numbers, the §5 gap matrix, engine defects and the go/no-go decision are in
[`docs/adr/0002-engine-evaluation.md`](../../docs/adr/0002-engine-evaluation.md).
