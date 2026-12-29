# librqbit

A fully featured, easy to use torrent downloading library used as a backbone of [rqbit](https://github.com/ikatson/rqbit).

## Basic example
See [examples on GitHub](https://github.com/ikatson/rqbit/tree/main/crates/librqbit/examples).

## Documentation
[librqbit at docs.rs](https://docs.rs/librqbit/latest/librqbit/)

## Swarm vendor notes

Swarm carries small documented patches to this crate; see
`docs/adr/0013-phase3-engine-gap-closures.md`.

Upstream's `webui/` directory (the React web UI) was removed from this
vendored copy on 2026-12-29. Swarm never enables librqbit's `webui` feature
(`swarm-engine` uses `default-features = false` with only `rust-tls` and
`http-api-client`), so the directory was dead weight and contains a separate
React UI that Swarm does not use. The `webui` Cargo feature is intentionally
unsupported in this vendored copy and must not be enabled; the desktop UI lives
in `apps/app/ui` (Svelte 5).