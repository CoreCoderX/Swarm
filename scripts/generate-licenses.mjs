// Generates docs/licenses/THIRD-PARTY-NOTICES.txt from the committed Cargo.lock
// and pnpm-lock.yaml. Rust license text comes from cargo-about (about.toml and
// about.hbs); JavaScript production dependencies come from `pnpm licenses
// list`. Run `just licenses` to regenerate and `just licenses-check` (CI) to
// fail when the committed report is stale.

import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const checkOnly = process.argv.includes("--check");
const reportPath = join(root, "docs", "licenses", "THIRD-PARTY-NOTICES.txt");
const aboutConfig = join(root, "about.toml");
const aboutTemplate = join(root, "about.hbs");
const manifestPath = join(root, "Cargo.toml");

function fail(message) {
  process.stderr.write(`generate-licenses: ${message}\n`);
  process.exit(1);
}

function run(command, args, options = {}) {
  const result = spawnSync(command, args, {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
    ...options,
  });
  if (result.error !== undefined) {
    fail(`${command} failed to start: ${result.error.message}`);
  }
  if (result.status !== 0) {
    const detail = `${result.stdout ?? ""}${result.stderr ?? ""}`.trim();
    fail(`${command} ${args.join(" ")} exited with ${result.status}\n${detail}`);
  }
  return result.stdout ?? "";
}

function normalizeText(text) {
  return (
    text
      .replace(/\r\n?/g, "\n")
      .split("\n")
      .map((line) => line.replace(/[ \t]+$/u, ""))
      .join("\n")
      .replace(/\n{4,}/gu, "\n\n\n")
      .trim() + "\n"
  );
}

function generateRustNotices(directory) {
  const output = join(directory, "rust-notices.txt");
  const binary = process.env["CARGO_ABOUT_BIN"] ?? "cargo-about";
  const args = [
    "generate",
    "--config",
    aboutConfig,
    "--manifest-path",
    manifestPath,
    "--locked",
    "--workspace",
    "--fail",
    aboutTemplate,
    "--output-file",
    output,
  ];
  run(binary, args);
  if (!existsSync(output)) {
    fail("cargo-about did not write its output file");
  }
  const rust = normalizeText(readFileSync(output, "utf8"));
  const usedBy = (rust.match(/^Used by:$/gmu) ?? []).length;
  if (usedBy < 50) {
    fail(`cargo-about output looks incomplete (${usedBy} license groups)`);
  }
  if (rust.includes(root)) {
    fail("cargo-about output contains an absolute repository path");
  }
  return rust;
}

function pnpmLicenses(workspaceDirectory) {
  const args = ["licenses", "list", "--json", "--prod", "--dir", workspaceDirectory];
  const command = process.platform === "win32" ? "pnpm.cmd" : "pnpm";
  const stdout = run(command, args, {
    shell: process.platform === "win32",
  });
  const parsed = JSON.parse(stdout);
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    fail(`unexpected pnpm licenses output for ${workspaceDirectory}`);
  }
  return parsed;
}

function licenseFiles(packageDirectory) {
  if (!existsSync(packageDirectory) || !statSync(packageDirectory).isDirectory()) {
    fail(`missing JavaScript dependency directory: ${packageDirectory}`);
  }
  return readdirSync(packageDirectory, { withFileTypes: true })
    .filter(
      (entry) => entry.isFile() && /^(?:licen[cs]e|copying|notice)(?:[.-].*)?$/iu.test(entry.name),
    )
    .map((entry) => entry.name)
    .sort((left, right) => (left < right ? -1 : left > right ? 1 : 0));
}

function collectJavaScriptPackages() {
  const packages = new Map();
  for (const workspace of ["apps/app/ui", "packages/ui"]) {
    const licenses = pnpmLicenses(workspace);
    for (const entries of Object.values(licenses)) {
      if (!Array.isArray(entries)) {
        continue;
      }
      for (const entry of entries) {
        if (typeof entry !== "object" || entry === null || !Array.isArray(entry.paths)) {
          continue;
        }
        for (const packageDirectory of entry.paths) {
          if (typeof packageDirectory !== "string") {
            continue;
          }
          const manifestFile = join(packageDirectory, "package.json");
          if (!existsSync(manifestFile)) {
            fail(`missing package.json for JavaScript dependency at ${packageDirectory}`);
          }
          const manifest = JSON.parse(readFileSync(manifestFile, "utf8"));
          const name = String(manifest.name ?? entry.name ?? "");
          const version = String(manifest.version ?? "");
          const license = String(manifest.license ?? entry.license ?? "");
          if (name === "" || version === "" || license === "") {
            fail(`incomplete JavaScript dependency metadata at ${packageDirectory}`);
          }
          const key = `${name}@${version}`;
          if (packages.has(key)) {
            continue;
          }
          const files = licenseFiles(packageDirectory);
          if (files.length === 0) {
            fail(`no license file found for JavaScript dependency ${key}`);
          }
          const texts = files.map((file) => {
            const text = normalizeText(readFileSync(join(packageDirectory, file), "utf8"));
            if (text.trim() === "") {
              fail(`empty license file ${file} for JavaScript dependency ${key}`);
            }
            return `--- ${file} ---\n\n${text}`;
          });
          packages.set(key, { name, version, license, text: texts.join("\n") });
        }
      }
    }
  }
  return [...packages.values()].sort((left, right) => {
    const leftKey = `${left.name}\u0000${left.version}`;
    const rightKey = `${right.name}\u0000${right.version}`;
    return leftKey < rightKey ? -1 : leftKey > rightKey ? 1 : 0;
  });
}

function generateJavaScriptNotices() {
  const packages = collectJavaScriptPackages();
  if (packages.length === 0) {
    fail("no JavaScript production dependencies found");
  }
  const blocks = packages.map((pkg) => {
    const divider = "-".repeat(80);
    return `${divider}\n${pkg.name} ${pkg.version} (${pkg.license})\n${divider}\n\n${pkg.text}`;
  });
  return {
    count: packages.length,
    text: normalizeText(blocks.join("\n")),
  };
}

function buildNotices(rustNotices, jsNotices) {
  const divider = "=".repeat(80);
  const swarmLicense = normalizeText(readFileSync(join(root, "LICENSE"), "utf8"));
  const sections = [
    `${divider}\nSWARM THIRD-PARTY NOTICES\n${divider}\n\n` +
      "Swarm is free software licensed under the GNU General Public License,\n" +
      "version 3 or (at your option) any later version. See the LICENSE file\n" +
      "shipped with the application and reproduced at the end of this document.\n\n" +
      "This document lists the Rust and JavaScript third-party components\n" +
      "distributed with Swarm and their license texts. It is generated from the\n" +
      "committed Cargo.lock, pnpm-lock.yaml, and package metadata by\n" +
      "`just licenses`; do not edit it by hand.\n\n" +
      "Optional Windows libmpv Tier 2 playback is not bundled in Swarm's\n" +
      "release installers (ADR-0022); the app falls back to Tier 1 WebView\n" +
      "playback. A libmpv binary supplied separately by the user is not part\n" +
      "of this distribution.\n",
    `${divider}\nRUST DEPENDENCIES (Cargo)\n${divider}\n\n${rustNotices}`,
    `${divider}\nJAVASCRIPT DEPENDENCIES (pnpm, production)\n${divider}\n\n${jsNotices.text}`,
    `${divider}\nSWARM LICENSE (GPL-3.0-or-later)\n${divider}\n\n${swarmLicense}`,
  ];
  return normalizeText(sections.join("\n"));
}

const temporary = mkdtempSync(join(tmpdir(), "swarm-licenses-"));
try {
  const rustNotices = generateRustNotices(temporary);
  const jsNotices = generateJavaScriptNotices();
  const notices = buildNotices(rustNotices, jsNotices);
  if (checkOnly) {
    if (!existsSync(reportPath)) {
      fail("docs/licenses/THIRD-PARTY-NOTICES.txt is missing; run `just licenses`");
    }
    const committed = readFileSync(reportPath, "utf8");
    if (committed !== notices) {
      fail(
        "docs/licenses/THIRD-PARTY-NOTICES.txt is stale; run `just licenses` and commit the result",
      );
    }
    process.stdout.write(
      `licenses: OK (${jsNotices.count} JavaScript production packages, report ${Buffer.byteLength(notices)} bytes)\n`,
    );
  } else {
    mkdirSync(dirname(reportPath), { recursive: true });
    const staged = `${reportPath}.tmp-${process.pid}`;
    writeFileSync(staged, notices, "utf8");
    renameSync(staged, reportPath);
    process.stdout.write(
      `licenses: wrote ${reportPath} (${jsNotices.count} JavaScript production packages, ${Buffer.byteLength(notices)} bytes)\n`,
    );
  }
} finally {
  rmSync(temporary, { recursive: true, force: true });
}
