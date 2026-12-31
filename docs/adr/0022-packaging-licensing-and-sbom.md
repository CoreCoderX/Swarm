# ADR-0022: Packaging, third-party license notices, and release SBOM

- **Status:** Accepted
- **Date:** 2026-12-31
- **Deciders:** Engineering agent (Phase 6 implementation)
- **Related tasks:** T6.2
- **Related ADRs:** ADR-0018, ADR-0020, ADR-0021

## Context

T6.2 requires reproducible desktop installers (Windows MSI/NSIS, macOS DMG,
Linux deb/rpm/AppImage, Flatpak manifest), reproducible-build notes, a release
SBOM, and third-party license report generation. Swarm is licensed
`GPL-3.0-or-later`: every official installer and the in-app About panel must
ship the GPL license text and the third-party notices for the exact locked
dependency set (`AGENTS.md` §5.4, §8, §12).

Two constraints shape the decision:

1. **Windows libmpv is not cleared for bundling yet.** ADR-0020 pins a GPLv3
   `libmpv-2.dll` build and records that a release bundling the DLL must ship
   GPLv3 text/notices and a corresponding-source offer. No corresponding-source
   archive/mirror has been approved by a human, so official installers exclude
   the DLL and the app falls back to Tier 1 WebView playback (ADR-0016).
2. **Flatpak sandbox limits host integrations.** Flatpak sets `FLATPAK_ID` for
   the running app. `tauri-plugin-autostart` (backed by `auto-launch`) writes an
   XDG autostart file inside the sandbox pointing at `/app/bin/swarm-app`, which
   the host session cannot launch. External-player paths and completion
   programs are confined to the sandbox view of the filesystem.

Tooling availability was checked before choosing the pipeline: `cargo-about`
0.9.3 generates the Rust notice report from `about.toml`/`about.hbs`;
`cargo-cyclonedx` 0.5.10 generates the Rust CycloneDX 1.6 SBOM; pnpm 12.17
provides `pnpm licenses list --prod --json` and
`pnpm sbom --sbom-format cyclonedx --sbom-spec-version 1.6 --prod --lockfile-only`.
Both Rust tools are installed by the pinned `taiki-e/install-action` in CI.

## Options considered

### Option A — Hand-maintained license and SBOM files

Write `THIRD-PARTY-NOTICES.txt` and an SBOM by hand and update them on
dependency bumps. Cheap initially, but drifts silently as `Cargo.lock` and
`pnpm-lock.yaml` change and fails the reproducibility requirement.

### Option B — Generated notices and SBOM with freshness/determinism gates

Generate the notices from the committed lockfiles with `cargo-about` and
`pnpm licenses`, commit the report at `docs/licenses/THIRD-PARTY-NOTICES.txt`,
and fail CI/`just check` when regenerating differs. Generate the CycloneDX 1.6
SBOM from the same lockfiles, normalize machine-specific paths, rebuild the
JavaScript dependency graph from `pnpm list --prod --depth Infinity --json`
because `pnpm sbom` attributes workspace transitive edges
nondeterministically, derive the serial number from the normalized content, and
make `just sbom-check` regenerate twice with `SOURCE_DATE_EPOCH=0` and compare
bytes.

### Option C — Bundle libmpv with a source offer now

Include `libmpv-2.dll` in Windows installers and publish a GPLv3 source offer.
Rejected for T6.2: the pinned binary's corresponding-source archive/mirror and
legal wording are unresolved and need human/legal approval (H6). Excluding the
DLL keeps official installers clearly GPLv3-compliant; Tier 1 playback remains
the shipped path. The runtime loader still honors `SWARM_LIBMPV_PATH` for a
user-supplied DLL, which is not part of Swarm's distribution.

## Decision

Choose **Option B** and exclude libmpv from official installers.

- **Bundle metadata and resources:** `apps/app/src-tauri/tauri.conf.json` sets
  `bundle.license = "GPL-3.0-or-later"`, `bundle.licenseFile = "../../../LICENSE"`,
  and explicit `bundle.resources` mappings for `licenses/LICENSE` and
  `licenses/THIRD-PARTY-NOTICES.txt`. Explicit resource files replace Tauri's
  implicit resource-directory copy, so `apps/app/src-tauri/resources/libmpv-2.dll`
  is never packaged. The development-only `export_bindings` binary is declared
  with `required-features = ["bindings"]` in the Tauri package so
  `tauri build` (`cargo build --bins`) and Tauri's bundler skip it; only
  `swarm-app` is installed. `scripts/tauri-build.mjs` re-verifies the license
  metadata, both resource mappings, absence of any `libmpv` resource entry,
  and the expected installer artifacts for the host platform before/after
  `tauri build`.
- **Platform installer configuration:**
  - `tauri.windows.conf.json` builds **MSI** (`wix.upgradeCode`
    `0738e36c-976a-56a1-b6a5-6dad3124de7e`, `language = "en-US"`,
    `allowDowngrades = false`) and **NSIS** (`installMode = "currentUser"`,
    `languages = ["English"]`, no language selector).
  - `tauri.macos.conf.json` builds **app + DMG** with
    `minimumSystemVersion = "10.13"` and `hardenedRuntime = true`.
  - `tauri.linux.conf.json` builds **deb, rpm, AppImage**
    (`appimage.bundleMediaFramework = true`) and installs
    `packaging/linux/dev.swarm.client.metainfo.xml` into
    `/usr/share/metainfo/` for deb and rpm.
  - `packaging/flatpak/dev.swarm.client.yml` is the local Flatpak manifest. It
    extracts the `.deb` produced by `just build` into `/app` and installs the
    desktop file, icons, and AppStream metainfo. Finish args grant only
    Wayland/X11, PulseAudio, DRI, IPC, network, `home`, notifications, secrets,
    StatusNotifierWatcher, and a tray-icon runtime directory.
- **License notices pipeline:** `about.toml` keeps the accepted license list
  aligned with `deny.toml` (GPL-3.0-or-later-compatible) and covers every
  desktop/Android target. `about.hbs` renders license groups with the crate
  list. `scripts/generate-licenses.mjs` runs `cargo-about --locked --workspace
--fail`, collects `pnpm licenses list --json --prod` license files from
  `apps/app/ui` and `packages/ui`, normalizes line endings/trailing whitespace,
  and writes the deterministically ordered report. `just licenses-check` and
  `just check` fail when the committed report is stale.
- **In-app About view:** `third_party_notices` IPC returns the app version
  (from `CARGO_PKG_VERSION`) and the notices text compiled from
  `docs/licenses/THIRD-PARTY-NOTICES.txt`. The Settings About section loads it
  on demand and shows it in a read-only `<textarea>` (plain text, never HTML).
  The UI maps errors through the existing error envelope.
- **SBOM:** `scripts/generate-sbom.mjs` merges the normalized Rust
  `cargo-cyclonedx` SBOM (all targets, Tauri shell manifest) with production
  JavaScript components from `pnpm sbom`/`pnpm list`, adds the GPL root
  component, sorts components/dependencies, checks reachability, validates no
  absolute repository paths or machine-specific purls remain, and writes
  `dist/sbom/swarm-<version>.cdx.json` atomically. The SBOM carries
  `swarm:libmpv:bundled=false`. The output directory is gitignored (generated
  per release); `just sbom-check` proves byte-for-byte determinism with
  `SOURCE_DATE_EPOCH=0`.
- **Flatpak runtime handling:** `AppPlatformDto` gains a `flatpak` variant.
  `current_platform()` reports it on non-Android Linux when `FLATPAK_ID` is set
  and non-empty. The UI treats `flatpak` as a desktop platform for shell labels
  and external-source subscription (the tray and file/link handling still
  exist), while `DesktopSection` disables the start-on-login switch and shows a
  dedicated localized note instead of a dead control. `TauriAutostart` returns
  `desktop_autostart_failed` with rule `flatpak` from `enable`/`disable` and
  reports `is_enabled = false` so the startup reconciliation stays quiet.
- **Reproducible-build notes:** `docs/runbooks/reproducible-builds.md` records
  what is verified deterministic (license report freshness, SBOM bytes), what
  is pinned (`Cargo.lock`, `pnpm-lock.yaml`, Rust/Node/pnpm/just versions, CI
  action SHAs), and the remaining platform/toolchain nondeterminism (code
  signing timestamps, MSI component identity/timestamps, AppImage/Flatpak
  metadata timestamps, webview bootstrap downloads). Bit-for-bit installer
  reproduction is not claimed until CI verifies it on each OS.

## Consequences

- **Positive:** installers and the in-app About view always reflect the exact
  locked dependencies; stale notices fail CI; the SBOM is reproducible from the
  lockfiles and excludes machine paths; no GPLv3 libmpv obligation is triggered
  by official binaries; Flatpak users get truthful settings instead of a switch
  that cannot work.
- **Negative / costs:** CI must install `cargo-about` and `cargo-cyclonedx`;
  `just check` needs network-free local tool installs and `pnpm licenses list`
  requires installed `node_modules`. Release builds exclude Windows Tier 2
  libmpv (users only get Tier 1 unless they supply `SWARM_LIBMPV_PATH`).
  Flatpak builds cannot offer start-on-login or unrestricted external-player
  paths. macOS DMG, Linux deb/rpm/AppImage, and Flatpak artifacts could not be
  built on the Windows-only development host and remain **Needs human
  verification** in CI/Linux/macOS.
- **Follow-ups:** T6.3 adds signed, channel-aware updates and release
  publishing; code signing and notarization remain H6 (unsigned installers are
  acceptable for now). Revisit libmpv bundling only after the corresponding
  source archive/mirror and legal approval exist. Flatpak manifest/AppStream
  metadata must be linted with `flatpak-builder-lint` on Linux.

## Evidence and sources

- Tauri 2 config schema for pinned `@tauri-apps/cli` 2.13.1
  (`node_modules/.pnpm/@tauri-apps+cli@2.13.1/node_modules/@tauri-apps/cli/config.schema.json`):
  verified `windows.allowDowngrades`, `wix.upgradeCode/language`,
  `nsis.installMode/languages/displayLanguageSelector`,
  `macOS.minimumSystemVersion/hardenedRuntime`,
  `linux.appimage.bundleMediaFramework`, `deb.files`/`rpm.files`; Tauri docs
  confirm `tauri.<platform>.conf.json` platform config merging.
- Flatpak documentation: Flatpak sets `FLATPAK_ID` to the running app ID; the
  manifest limitations were verified from `auto-launch` behavior (sandbox-only
  XDG autostart path).
- Local verification on 2026-12-31 (Windows host): `just licenses-check`
  passed; `just sbom-check` reported deterministic output (five consecutive
  passes, 735,622 bytes); `just build` produced the MSI and NSIS installers,
  whose extracted/scripted contents contain only `swarm-app.exe`,
  `licenses/LICENSE`, and `licenses/THIRD-PARTY-NOTICES.txt`. Final build
  results and checks are recorded in `PROGRESS.md`.
- Windows 11 NSIS real install/uninstall verification on final HEAD `98ef9e3`
  (2026-12-31): NSIS `Swarm_0.1.0_x64-setup.exe` 8,126,299 bytes, MSI
  11,481,088 bytes, installed `swarm-app.exe` 30,612,480 bytes. Silent
  per-user install placed `swarm-app.exe` and `licenses/` under
  `%LOCALAPPDATA%\Swarm`, created the Start Menu shortcut and HKCU uninstall
  entry `Swarm` 0.1.0; silent uninstall exited 0 and removed them plus the
  Swarm `magnet`/`BitTorrent metainfo` classes, restoring the prior `.torrent`
  state. Details are in `docs/reviews/phase-6/README.md`; MSI
  install/uninstall and macOS/Linux/Flatpak packaging remain **Needs human
  verification**.
- Files: `apps/app/src-tauri/tauri*.conf.json`, `about.toml`, `about.hbs`,
  `scripts/generate-licenses.mjs`, `scripts/generate-sbom.mjs`,
  `scripts/tauri-build.mjs`, `packaging/`, `crates/swarm-ipc/src/about.rs`,
  `apps/app/ui/src/lib/features/settings/AboutSection.svelte`, `justfile`,
  `.github/workflows/ci.yml`, `docs/runbooks/release.md`,
  `docs/runbooks/reproducible-builds.md`.
