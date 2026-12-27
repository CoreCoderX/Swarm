# Security Policy

Swarm is a peer-to-peer client: it parses hostile input from the network and
handles the user's files, network identity, and third-party API keys. We take
security reports seriously.

## Reporting a vulnerability

**Do not open a public issue, discussion, or pull request for a vulnerability.**

Use GitHub's private vulnerability reporting on the repository
("Security" → "Report a vulnerability"). If that is unavailable, contact the
maintainers listed in `CODEOWNERS` privately.

Include:

- affected commit or version and platform;
- steps to reproduce, proof-of-concept input, or crash log (redact API keys,
  IP addresses, and personal file paths);
- impact assessment (confidentiality, integrity, availability, privacy).

We aim to acknowledge reports within 72 hours and to agree on a disclosure
timeline with the reporter. Please allow time for a fix and release before any
public disclosure.

## Scope

In scope:

- The Rust crates in this repository, the Tauri shell, the Svelte UI, and the
  bundled Android plugins.
- Path traversal or file overwrite through torrent metadata or subtitles.
- Loopback stream server weaknesses (token leakage, Host/Origin bypass, DNS
  rebinding, serving files outside an active session).
- Leakage of Prowlarr API keys or other secrets into the SQLite database, logs,
  diagnostics bundles, crash output, or the UI.
- Server-side request forgery through indexer results or redirects.
- Remote code execution or memory-safety issues in code we own.

Out of scope:

- Vulnerabilities in third-party dependencies without a plausible path to impact
  Swarm users (report them upstream; tell us if Swarm is affected).
- Issues that require a compromised local machine or a user deliberately running
  untrusted local programs.
- The security of the user's own Prowlarr server, torrent content they choose to
  download, or their peer-to-peer traffic beyond what the app claims to protect.
- Missing hardening features that are already tracked in `TASK.md`.

## Safe harbor

We will not pursue legal action against researchers who act in good faith,
test only against their own data and instances, avoid privacy violations and
service disruption, and give us reasonable time to fix the issue before public
disclosure.

## Related documents

- `docs/security/threat-model.md`
- `docs/adr/0004-playback-tiers.md` (loopback server controls)
- `docs/adr/0005-prowlarr-contract.md` (SSRF and secret handling)
