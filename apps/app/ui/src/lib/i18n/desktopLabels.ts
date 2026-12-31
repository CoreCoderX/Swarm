// Localized labels for OS-level desktop surfaces (tray tooltip/menu and
// completion notifications). Rust never holds user-facing prose; the app shell
// pushes these values through `desktop_set_labels` whenever the catalog or
// locale changes.

import type { ShellLabelsDto } from "#lib/ipc/index.ts";
import { t } from "./index.svelte.ts";

/** Builds the shell label DTO from the active UI localization catalog. */
export function desktopLabels(): ShellLabelsDto {
  return {
    trayTooltip: t("shell.tray.tooltip"),
    trayShow: t("shell.tray.show"),
    trayQuit: t("shell.tray.quit"),
    notificationTitle: t("shell.notification.title"),
    notificationBody: t("shell.notification.body"),
  };
}
