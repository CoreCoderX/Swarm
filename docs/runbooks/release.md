# Release runbook (T6.2 packaging, T6.3 updater)

This runbook covers producing and verifying desktop installers, the license
report, the release SBOM, and signed updater provisioning. See ADR-0022 and
ADR-0023 for the decisions behind these steps and
`docs/runbooks/reproducible-builds.md` for reproducibility details.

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

## 5. Signed updater provisioning and release build (T6.3, ADR-0023)

Updater signing keys and release endpoints are human-owned decisions (TASK.md
H5/H6). No keypair or production endpoint exists in the repository, and
unsigned builds report `Unconfigured` in Settings -> Update and fail closed.
Do not invent keys or commit private keys, passwords, or signed artifacts to
the repo; keep them in CI secrets or an operator-controlled secret store.

### Keypair and endpoints

1. Generate one minisign keypair for all channels (outside the repository):

   ```sh
   pnpm --dir apps/app exec tauri signer generate --write-keys <path-outside-repo>/swarm-updater.key
   ```

   The command prints the public key and writes the password-protected private
   key. Store the private key and password only as CI secrets
   (`TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`); store
   the public key as the non-secret `SWARM_UPDATER_PUBKEY` build variable. The
   password is also accepted via `--password`/`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`
   but must not appear in shell history or logs.

2. Host two separate HTTPS manifest endpoints (stable and beta); no HTTP,
   credentials, or fragments are accepted, and there is no channel fallback:

   - `SWARM_UPDATER_STABLE_ENDPOINT`: absolute `https` URL of the stable
     `latest.json` manifest.
   - `SWARM_UPDATER_BETA_ENDPOINT`: absolute `https` URL of the beta
     `latest.json` manifest.

   Both are compile-time values read with `option_env!`; changing them requires
   rebuilding the app. A build with a missing/invalid pubkey or no endpoints
   reports `Unconfigured`; selecting a channel with no endpoint also fails
   closed with `update_unconfigured`. Invalid values log only fixed tokens
   (`*_invalid`), never their contents.

### Signed release build

The base `apps/app/src-tauri/tauri.conf.json` deliberately omits
`bundle.createUpdaterArtifacts` so `just build`/unsigned builds do not need
signing secrets. For a signed release build, supply the signing secrets, the
provisioning values, and a config override that enables updater artifacts:

```sh
export TAURI_SIGNING_PRIVATE_KEY="<private key from secret store>"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD="<password from secret store>"
export SWARM_UPDATER_PUBKEY="<public key>"
export SWARM_UPDATER_STABLE_ENDPOINT="https://<stable-host>/latest.json"
export SWARM_UPDATER_BETA_ENDPOINT="https://<beta-host>/latest.json"
export CARGO_BUILD_JOBS=2
pnpm --dir apps/app exec tauri build \
  --config '{"bundle":{"createUpdaterArtifacts":true}}'
```

Run this per target OS/arch on its own runner (Windows MSI/NSIS, macOS app/DMG,
Linux deb/rpm/AppImage; Flatpak is not an updater target). Tauri emits the
platform updater artifacts and `.sig` files alongside the installers; record
their paths and sizes. Verify the signature on the target OS before publishing.

### Channel manifests and publication

- Publish a static manifest per channel at the configured endpoint. The plugin
  parses the standard static format:

  ```json
  {
    "version": "0.2.0",
    "notes": "Release notes shown as plain text in Settings -> Update.",
    "pub_date": "2026-12-31T12:00:00Z",
    "platforms": {
      "windows-x86_64": {
        "signature": "<contents of the generated .sig file>",
        "url": "https://<artifact-host>/Swarm_0.2.0_x64-setup.exe"
      },
      "darwin-aarch64": { "signature": "...", "url": "..." },
      "darwin-x86_64": { "signature": "...", "url": "..." },
      "linux-x86_64": { "signature": "...", "url": "..." }
    }
  }
  ```

  Target keys use `{os}-{arch}-{installer}` first
  (`windows-x86_64-msi`/`-nsis`, `linux-x86_64-appimage`, etc.) and then fall
  back to `{os}-{arch}` where `os` is `windows`/`darwin`/`linux` and `arch` is
  `x86_64`/`aarch64`. Include only targets you built and verified.

- Updater artifact URLs must be HTTPS. The download URL is fetched through the
  configured proxy/interface policy and must not redirect more than five times.
- Keep stable and beta manifests and artifacts separate. `allowDowngrades` is
  `false` and `requireSignedVersion` is `true`; a manifest must announce a
  version newer than the installed app and its signature must be bound to the
  same version (Tauri sets `--app-version` automatically when building).
- Never copy a beta manifest into the stable endpoint or vice versa; there is
  no channel fallback.

### Verification on the target OS (Needs human verification)

1. Install a signed older version, enable Settings -> Update, choose a channel,
   and click Check for updates. Confirm the status shows the announced version,
   date, and plain-text notes, and that the update check request carries no
   user/install identifiers.
2. Click Download and install. Confirm progress reaches Ready and installation
   restarts (macOS/Linux) or exits into the installer (Windows), and the
   reopened app reports the new version.
3. Tamper with the manifest signature or artifact and confirm download/install
   fails with `update_download_failed`/rule `signature` and no install occurs.
4. Cancel during checking and downloading; confirm checking returns to Idle,
   downloading returns to Available with retry, and no partial payload remains.
5. Configure a proxy or interface binding and confirm update traffic follows
   it; on Windows with an interface binding configured, confirm the command
   fails closed with `update_unsupported`/rule `interface_unsupported`.
6. Confirm manual rollback: reinstall the previous signed release from the
   releases page; user data and settings are preserved and automatic downgrade
   is rejected.

All of the above require provisioning H5/H6 and are **Needs human
verification** until keys, endpoints, and signed installers exist.

## 6. Verify artifacts before publishing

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
6. Code signing/notarization certificates are **not** configured yet (H6). Do
   not claim OS-signed builds until certificates exist and signature
   verification is run on the target OS. Updater signing is separate (section 5) and also requires H5/H6 provisioning.
