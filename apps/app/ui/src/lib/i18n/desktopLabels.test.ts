import { describe, expect, test } from "vitest";

import { desktopLabels } from "./desktopLabels.ts";
import { enMessages } from "./messages";

describe("desktop shell labels", () => {
  test("builds the shell-label DTO from the active localization catalog", () => {
    expect(desktopLabels()).toEqual({
      trayTooltip: "Swarm",
      trayShow: "Show Swarm",
      trayQuit: "Quit Swarm",
      notificationTitle: "Download complete",
      notificationBody: "{name} finished downloading.",
    });
  });

  test("keeps labels within the shell limits with the name placeholder for notifications", () => {
    const labels = desktopLabels();
    const values = Object.values(labels);
    for (const value of values) {
      expect(value.trim().length).toBeGreaterThan(0);
      expect([...value].length).toBeLessThanOrEqual(120);
      for (const character of value) {
        const code = character.codePointAt(0);
        if (code === undefined) {
          throw new Error("expected a code point");
        }
        expect(code >= 0x20 && code !== 0x7f && (code < 0x80 || code > 0x9f)).toBe(true);
      }
    }
    expect(labels.notificationBody).toContain("{name}");
    expect(labels.trayTooltip).toBe(enMessages["shell.tray.tooltip"]);
    expect(labels.notificationTitle).toBe(enMessages["shell.notification.title"]);
  });
});
