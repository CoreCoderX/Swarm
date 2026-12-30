# Release runbook (T6.2 packaging)

This runbook covers producing and verifying desktop installers, the license
report, and the release SBOM. See ADR-0022 for the decisions behind these
steps and `docs/runbooks/reproducible-builds.md` for reproducibility details.

## Prerequisites

- Rust 1.99.0 (`rust-toolchain.toml`), Node.js 22+, pnpm 12, and `just` 1.60+.
- `cargo-deny` 0.22+, `cargo-audit` 0.23+, `cargo-about` 0.9.3, and
  `cargo-cyclonedx` 0.5.10 on `PATH`, or set `CARGO_ABOUT_BIN` /
  `CARGO_CYCLONEDX_BIN` to their executables. CI installs the pinned versions
  with `taiki-e/install-action`.
- Installed JavaScript dependencies (`just setup` / `pnpm install
--frozen-lockfile`); license generation and SBOM normalization read
  `node_modules`.
- Platform build prerequisites from the official Tauri 2 guide: WebView2 on
  Windows; Xcode command-line tools on macOS; on Debian/Ubuntu, `libwebkit2gtk-4.1-dev`,
  `build-essential`, `curl`, `wget`, `file`, `libxdo-dev`, `libssl-dev`,
  `libayatana-appindicator3-dev`, `librsvg2-dev`.
- Optional Linux Flatpak build: `flatpak`, `flatpak-builder`, the
  `org.gnome.Platform//51` runtime and `org.gnome.Sdk//51` SDK, and `ar`/`tar`
  (used by the manifest's `simple` builder).

Never commit signing keys, certificates, or keystore passwords. Unsigned
installers are acceptable for now (open decision H6); signing and notarization
credentials are supplied only through CI secrets when available.

## 1. Verify the committed sources

```sh
just check            # full quality gate, including licenses-check and sbom-check
```

`just check` fails when `docs/licenses/THIRD-PARTY-NOTICES.txt` is stale. To
refresh it after dependency changes:

```sh
just licenses         # regenerate docs/licenses/THIRD-PARTY-NOTICES.txt
just licenses-check   # verify the committed report matches the lockfiles
just sbom-check       # verify two SOURCE_DATE_EPOCH=0 SBOM runs are byte-identical
```

## 2. Build installers

```sh
just build            # node scripts/tauri-build.mjs (CARGO_BUILD_JOBS=2)
```

`scripts/tauri-build.mjs` checks the GPL metadata, `bundle.licenseFile`, the
explicit `bundle.resources` mappings (`licenses/LICENSE` and
`licenses/THIRD-PARTY-NOTICES.txt`), and that no `libmpv` resource is listed
before running `tauri build`. Afterwards it verifies the expected artifacts
and fails when one is missing:

| Host    | Expected artifacts under `target/release/bundle/` |
| ------- | ------------------------------------------------- |
| Windows | `msi/*.msi`, `nsis/*.exe`                         |
| macOS   | `macos/Swarm.app`, `dmg/*.dmg`                    |
| Linux   | `deb/*.deb`, `rpm/*.rpm`, `appimage/*.AppImage`   |

Platform configuration files merged by Tauri:

- `apps/app/src-tauri/tauri.windows.conf.json`: MSI + NSIS, fixed WiX
  `upgradeCode`, `allowDowngrades = false`, NSIS per-user install, English.
- `apps/app/src-tauri/tauri.macos.conf.json`: app + DMG, minimum macOS 10.13,
  hardened runtime.
- `apps/app/src-tauri/tauri.linux.conf.json`: deb + rpm + AppImage, AppImage
  bundles the media framework, deb/rpm install the AppStream metainfo from
  `packaging/linux/dev.swarm.client.metainfo.xml`.

The `export_bindings` helper is a development tool gated behind the opt-in
`bindings` Cargo feature (`just bindings`/`just bindings-check`); installers
must contain only `swarm-app`, never `export_bindings`.

Official installers exclude `libmpv-2.dll` (ADR-0022); Windows falls back to
Tier 1 playback. Do not place the DLL in `bundle.resources`.

## 3. Generate the release SBOM

```sh
SOURCE_DATE_EPOCH="$(git log -1 --format=%ct)" just sbom
```

Output: `dist/sbom/swarm-<version>.cdx.json` (CycloneDX 1.6, Rust + production
JavaScript dependencies, GPL-3.0-or-later root component, property
`swarm:libmpv:bundled=false`). `dist/` is gitignored; regenerate per release.
Attach the SBOM and installer SHA-256 checksums to the release.

## 4. Flatpak manifest (Linux, local build)

The Flatpak manifest consumes the `.deb` from step 2, so build `just build` on
Linux first. Update the source path in `packaging/flatpak/dev.swarm.client.yml`
if the package version changes (currently `Swarm_0.1.0_amd64.deb`).

```sh
flatpak-builder --force-clean --user --install-deps-from=flathub \
  --repo=repo --install --jobs=2 \
  --override-source-date-epoch="$(git log -1 --format=%ct)" \
  build-dir packaging/flatpak/dev.swarm.client.yml
flatpak run dev.swarm.client
```

Clean up `build-dir/`, `repo/`, and `.flatpak-builder/` afterwards. Validate
the manifest and AppStream metadata on Linux before publishing:

```sh
flatpak-builder-lint manifest packaging/flatpak/dev.swarm.client.yml
flatpak-builder-lint appstream packaging/linux/dev.swarm.client.metainfo.xml
appstreamcli validate --no-net packaging/linux/dev.swarm.client.metainfo.xml
```

Known Flatpak limitations (documented in the manifest, UI, and ADR-0022):

- **Start-on-login is unavailable.** `auto-launch` only writes a sandbox-local
  XDG autostart entry pointing at `/app/bin/swarm-app`, which the host session
  cannot launch. Swarm detects `FLATPAK_ID` and reports `flatpak` from
  `app_platform`; Settings disables the start-on-login switch with a localized
  note, and the autostart seam rejects enable/disable with rule `flatpak`.
- **External players and "run program on completion"** run inside the sandbox
  filesystem view; host binaries outside the runtime are not generally
  available. The manifest comment records this. Internal (Tier 1) playback and
  web-seed/torrent downloads work normally with `--share=network` and
  `--filesystem=home`.

Flatpak builder/linter were not available on the Windows development host;
these steps need a Linux machine or Linux CI runner (**Needs human
verification**).

## 5. Verify artifacts before publishing

1. Confirm each installer contains the license resources under `licenses/`:
   - Windows MSI/NSIS: inspect the installed `resources/licenses/` directory.
   - macOS DMG/app: `Contents/Resources/licenses/`.
   - Linux deb/rpm/AppImage/Flatpak: `/usr/lib/Swarm/licenses/` or the
     equivalent resource directory.
2. Confirm no `libmpv-2.dll` is present in any installer (the build script
   already rejects a `libmpv` bundle resource entry).
3. Open Settings -> About and confirm the version and third-party notices
   load as plain text.
4. Compute and publish SHA-256 checksums for every artifact
   (`Get-FileHash -Algorithm SHA256` on PowerShell, `sha256sum` on
   Unix-like systems).
5. macOS/Linux artifacts cannot be built or smoke-tested on Windows; run the
   same `just build` step on macOS and Linux CI runners before release.
6. Signing/notarization/auto-update signing are **not** configured yet
   (H6; T6.3). Do not claim signed builds until certificates exist and
   signature verification is run on the target OS.
