// Shared pnpm invocation settings for repository scripts.
//
// `pnpm/setup` on Windows installs a `pnpm.exe` shim (no `pnpm.cmd`), while
// global npm installs provide `pnpm.cmd`, so invoking either literal name is
// brittle. Calling `pnpm` through the Windows shell lets cmd.exe resolve
// whichever executable is on PATH via PATHEXT; POSIX shells resolve `pnpm`
// directly without shell indirection.

export const pnpmCommand = "pnpm";
export const pnpmShell = process.platform === "win32";
