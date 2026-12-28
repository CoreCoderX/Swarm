// Fails the production build if dev-only mock IPC code leaked into the bundle.
// `pnpm build` runs Vite in production mode then this script; `pnpm build:mock`
// intentionally includes the mock and skips this check.

import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const outputDir = resolve(root, "build");
const MARKERS = ["swarm-mock-ipc", "installMockIpc", "mockIPC"];

function walk(dir) {
  const files = [];
  for (const entry of readdirSync(dir)) {
    const path = join(dir, entry);
    if (statSync(path).isDirectory()) {
      files.push(...walk(path));
    } else if (/\.(?:js|html|json)$/.test(entry)) {
      files.push(path);
    }
  }
  return files;
}

let files;
try {
  files = walk(outputDir);
} catch {
  process.stderr.write("production-bundle: build/ is missing; run vite build first\n");
  process.exit(1);
}

const hits = [];
for (const file of files) {
  const text = readFileSync(file, "utf8");
  for (const marker of MARKERS) {
    if (text.includes(marker)) {
      hits.push(`${relative(root, file)} contains ${marker}`);
    }
  }
}

if (hits.length > 0) {
  process.stderr.write(
    `production-bundle: dev-only mock IPC leaked into build:\n${hits.join("\n")}\n`,
  );
  process.exit(1);
}

process.stdout.write(
  `production-bundle: OK (${files.length} files checked, no mock IPC markers)\n`,
);
