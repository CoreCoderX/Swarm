import { afterEach, describe, expect, test } from "vitest";

import { formatNumber, i18n, t } from "./index.svelte.ts";
import { enMessages } from "./messages";

afterEach(() => {
  i18n.locale = "en";
});

describe("i18n catalog", () => {
  test("interpolates ICU placeholders used by the shell and diagnostics", () => {
    expect(t("diagnostics.responseSummary", { counter: 7, snapshotSeq: 1, deltaSeq: 2 })).toBe(
      "counter 7, snapshot #1, delta #2",
    );
    expect(t("diagnostics.runtimeValue", { runtime: t("shell.runtime.mock") })).toBe(
      "Runtime: Browser mock IPC",
    );
  });

  test("returns plain messages and formats numbers for the locale", () => {
    expect(t("shell.nav.diagnostics")).toBe("Diagnostics");
    expect(formatNumber(1000)).toBe(new Intl.NumberFormat("en").format(1000));
    expect(formatNumber(7)).toBe("7");
  });

  test("ships error messages for every IPC failure code", () => {
    expect(enMessages["error.ipc.internal"]).not.toBe("");
    expect(enMessages["error.ipc.unavailable"]).not.toBe("");
    expect(enMessages["error.ipc.invalid_request"]).not.toBe("");
  });
});
