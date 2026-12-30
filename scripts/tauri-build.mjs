// Builds the desktop application and its platform installers with Cargo's job
// count capped at 2 (AGENTS.md A16), then verifies that every expected bundle
// artefact exists. Run through `just build` or `just release-dry-run`.

import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, extname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const tauriDir = join(root, "apps", "app", "src-tauri");
const configPath = join(tauriDir, "tauri.conf.json");
const fetchesLibmpv = existsSync(join(tauriDir, "resources", "libmpv-2.dll"));

function fail(message) {
  process.stderr.write(`tauri-build: ${message}\n`);
  process.exit(1);
}

function verifyBundleSources() {
  const config = JSON.parse(readFileSync(configPath, "utf8"));
  const bundle = config.bundle;
  if (typeof bundle !== "object" || bundle === null) {
    fail("tauri.conf.json has no bundle section");
  }
  if (bundle.license !== "GPL-3.0-or-later") {
    fail("tauri.conf.json bundle.license must be GPL-3.0-or-later");
  }
  const licenseFile = bundle.licenseFile;
  if (typeof licenseFile !== "string" || licenseFile === "") {
    fail("tauri.conf.json is missing bundle.licenseFile");
  }
  const resolvedLicense = resolve(tauriDir, licenseFile);
  if (!existsSync(resolvedLicense)) {
    fail(`bundle.licenseFile does not exist: ${resolvedLicense}`);
  }
  const resources = bundle.resources;
  if (
    typeof resources !== "object" ||
    resources === null ||
    Array.isArray(resources) ||
    Object.keys(resources).length === 0
  ) {
    fail("tauri.conf.json bundle.resources must map explicit resource files");
  }
  for (const [source, destination] of Object.entries(resources)) {
    const resolvedSource = resolve(tauriDir, source);
    if (!existsSync(resolvedSource) || !statSync(resolvedSource).isFile()) {
      fail(`bundle resource source does not exist: ${source}`);
    }
    if (/libmpv/iu.test(source) || /libmpv/iu.test(String(destination))) {
      fail("release installers must not bundle libmpv (ADR-0022)");
    }
  }
  const destinations = Object.values(resources);
  for (const required of ["licenses/LICENSE", "licenses/THIRD-PARTY-NOTICES.txt"]) {
    if (!destinations.includes(required)) {
      fail(`bundle.resources must map ${required}`);
    }
  }
  if (fetchesLibmpv) {
    process.stdout.write(
      "tauri-build: an unused apps/app/src-tauri/resources/libmpv-2.dll exists; explicit bundle resources exclude it\n",
    );
  }
}

function targetDirectory() {
  const configured = process.env.CARGO_TARGET_DIR;
  if (configured === undefined || configured === "") {
    return join(root, "target");
  }
  return resolve(root, configured);
}

function collectFiles(directory, predicate) {
  if (!existsSync(directory)) {
    return [];
  }
  const results = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectFiles(path, predicate));
    } else if (entry.isFile() && predicate(path)) {
      results.push(path);
    }
  }
  return results;
}

function verifyExpectedArtifacts() {
  const bundleDir = join(targetDirectory(), "release", "bundle");
  const relativeBundle = relative(root, bundleDir);
  const checks = [];
  if (process.platform === "win32") {
    checks.push({
      label: "Windows MSI installer",
      files: collectFiles(join(bundleDir, "msi"), (path) => extname(path) === ".msi"),
    });
    checks.push({
      label: "Windows NSIS installer",
      files: collectFiles(join(bundleDir, "nsis"), (path) => extname(path) === ".exe"),
    });
  } else if (process.platform === "darwin") {
    const appDir = join(bundleDir, "macos", "Swarm.app");
    if (!existsSync(appDir) || !statSync(appDir).isDirectory()) {
      fail(`missing macOS application bundle: ${relative(root, appDir)}`);
    }
    checks.push({
      label: "macOS app bundle",
      files: [appDir],
    });
    checks.push({
      label: "macOS DMG installer",
      files: collectFiles(join(bundleDir, "dmg"), (path) => extname(path) === ".dmg"),
    });
  } else if (process.platform === "linux") {
    checks.push({
      label: "Linux Debian package",
      files: collectFiles(join(bundleDir, "deb"), (path) => extname(path) === ".deb"),
    });
    checks.push({
      label: "Linux RPM package",
      files: collectFiles(join(bundleDir, "rpm"), (path) => extname(path) === ".rpm"),
    });
    checks.push({
      label: "Linux AppImage",
      files: collectFiles(join(bundleDir, "appimage"), (path) => extname(path) === ".AppImage"),
    });
  } else {
    fail(`unsupported host platform: ${process.platform}`);
  }

  for (const check of checks) {
    if (check.files.length === 0) {
      fail(`missing ${check.label} under ${relativeBundle}`);
    }
    for (const file of check.files) {
      const size = statSync(file).isDirectory() ? 0 : statSync(file).size;
      const detail = size > 0 ? `${size} bytes` : "directory";
      process.stdout.write(`tauri-build: ${check.label}: ${relative(root, file)} (${detail})\n`);
    }
  }
}

verifyBundleSources();

const pnpmCommand = process.platform === "win32" ? "pnpm.cmd" : "pnpm";
const result = spawnSync(pnpmCommand, ["--dir", "apps/app", "exec", "tauri", "build"], {
  cwd: root,
  env: { ...process.env, CARGO_BUILD_JOBS: "2" },
  shell: process.platform === "win32",
  stdio: "inherit",
});
if (result.error !== undefined) {
  fail(`failed to start ${pnpmCommand}: ${result.error.message}`);
}
if (result.status !== 0) {
  process.exit(result.status ?? 1);
}

verifyExpectedArtifacts();
