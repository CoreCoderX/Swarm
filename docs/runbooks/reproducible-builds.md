# Reproducible builds and deterministic release metadata

This runbook records what Swarm pins and verifies for reproducible release
inputs and metadata, and what is not yet bit-for-bit reproducible. It
implements the notes required by T6.2 (ADR-0022).

## Pinned inputs

- Rust toolchain 1.99.0 via `rust-toolchain.toml`; MSRV 1.95 checked in CI.
- `Cargo.lock` and `pnpm-lock.yaml` are committed and must not be regenerated
  during a release build. `cargo-about` runs with `--locked`; CI uses
  `pnpm install --frozen-lockfile` and Cargo's committed locks.
- Tool versions: `just` 1.60.0, `cargo-deny` 0.22.3, `cargo-audit` 0.23.0,
  `cargo-about` 0.9.3, `cargo-cyclonedx` 0.5.10; GitHub Actions are pinned by
  commit SHA; Node.js 22 and pnpm 12 are set up by `pnpm/setup`.
- Release timestamps are taken from git (`git log -1 --format=%ct`) or an
  explicit `SOURCE_DATE_EPOCH`; SBOM checks always force
  `SOURCE_DATE_EPOCH=0`.

## Verified deterministic artefacts

These are checked locally by `just check` (and therefore CI):

- **Third-party notices:** `just licenses-check` regenerates
  `docs/licenses/THIRD-PARTY-NOTICES.txt` from `Cargo.lock`, `pnpm-lock.yaml`,
  and package metadata. Output is normalized (LF line endings, trimmed trailing
  spaces, collapsed blank lines) and compared byte-for-byte with the committed
  file.
- **SBOM:** `just sbom-check` runs `scripts/generate-sbom.mjs` twice in isolated
  child processes with `SOURCE_DATE_EPOCH=0` and fails unless both byte streams
  match. The script normalizes Rust `bom-ref`/purl values from the purl (no
  local paths or `download_url`/`path+file://`), rebuilds the JavaScript
  production dependency graph from `pnpm list --prod --depth Infinity --json`
  (the `pnpm sbom` workspace edge attribution is not stable), sorts every list,
  validates dependency reachability, and derives the CycloneDX serial number
  from the normalized content.

Observed on 2026-12-31 (Windows host, after T6.3 added
`tauri-plugin-updater 2.14.1` and the desktop update transport dependencies):
`just licenses-check` passed (6 JavaScript production packages, 577,424-byte
report); `just sbom-check` reported `sbom: deterministic (744374 bytes)`.
The release SBOM is not committed; it is generated per release at
`dist/sbom/swarm-<version>.cdx.json`.

## Reproducing release metadata

```sh
export SOURCE_DATE_EPOCH="$(git log -1 --format=%ct)"
just licenses-check
just sbom
# copy dist/sbom/swarm-<version>.cdx.json aside, delete dist/sbom, rerun, compare:
sha256sum dist/sbom/swarm-*.cdx.json
```

On Windows PowerShell use `Get-FileHash -Algorithm SHA256 dist\sbom\*.cdx.json`.
Two runs with the same lockfiles and `SOURCE_DATE_EPOCH` must produce the same
SHA-256 for the SBOM; `just sbom-check` already enforces this with epoch 0.

## Installer reproducibility status

Installer binaries are **not yet claimed bit-for-bit reproducible**. Two
builds of the same commit are expected to match in content (license notices,
excluded libmpv DLL, app binary inputs) but may differ in bytes because of:

- code signing and notarization timestamps (not configured yet; H6);
- signed updater artifacts and `.sig` files (T6.3; require key provisioning
  H5/H6) inherit the installer reproducibility limits above;
- MSI/NSIS metadata (cabinet/PE timestamps, randomized component identifiers)
  and WiX/NSIS tool versions installed on the runner;
- deb/rpm archive timestamps, compression, and package ordering;
- AppImage squashfs timestamps and runtime download;
- Flatpak/OSTree commit metadata and `SOURCE_DATE_EPOCH` handling in the
  build environment;
- Tauri/WebView2/MSVC/Xcode SDK patch versions and generated build-script
  output across toolchains.

Reproducibility procedure when comparing two release candidates on the same
OS and toolchain version:

1. Build from a clean checkout of the same commit with the same
   `SOURCE_DATE_EPOCH` and `CARGO_BUILD_JOBS=2` using `just build`.
2. Compute SHA-256 for every artifact and the SBOM
   (`scripts/tauri-build.mjs` prints artifact paths and sizes).
3. If hashes differ, compare extracted installed trees (license resources,
   binary list) and SBOMs first; record the differing artifacts and the
   toolchain versions in the release notes.
4. Verify at least one artifact opens and reports the expected version and
   About notices on each platform before publishing.

Until CI runs a two-build comparison on each OS, treat installer bit-for-bit
reproducibility as **Needs human verification**. The generated license report
and SBOM are the deterministic artefacts guaranteed by the current gates.
