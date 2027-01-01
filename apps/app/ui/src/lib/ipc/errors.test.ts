import { describe, expect, test } from "vitest";

import { t } from "../i18n/index.svelte.ts";
import { describeError, errorMessageKey, errorTargetsField } from "./errors";

describe("typed error presentation", () => {
  test("localizes known message keys and falls back for unknown ones", () => {
    expect(
      errorMessageKey({
        code: "torrent_not_found",
        message_key: "error.core.torrent_not_found",
        details: {},
      }),
    ).toBe("error.core.torrent_not_found");
    expect(
      errorMessageKey({
        code: "future_error",
        message_key: "error.future.unknown",
        details: {},
      }),
    ).toBe("error.ipc.internal");
  });

  test("prefers a rule-specific explanation over the generic request message", () => {
    const error = {
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field: "proxy_url", rule: "credentials" },
    };
    expect(describeError(error)).toBe(t("error.rule.credentials"));
    expect(describeError(error)).not.toBe(t("error.ipc.invalid_request"));
    expect(describeError({ ...error, details: { field: "proxy_url", rule: "future_rule" } })).toBe(
      t("error.ipc.invalid_request"),
    );
  });

  test("uses a field-specific message when a shared rule token names the wrong protocol", () => {
    const proxy = {
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field: "proxy_url", rule: "scheme" },
    };
    expect(describeError(proxy)).toBe(t("error.field.proxy_url.scheme"));
    expect(describeError(proxy)).toBe("Only socks5:// and socks5h:// addresses are supported.");
    const tracker = {
      ...proxy,
      details: { field: "trackers", rule: "scheme" },
    };
    expect(describeError(tracker)).toBe(t("error.rule.scheme"));
  });

  test("maps the label and path validation rules added for Phase 3", () => {
    for (const [rule, field] of [
      ["control_character", "label"],
      ["relative", "output_folder"],
      ["encoding", "output_folder"],
      ["nul", "output_folder"],
      ["interface_required", "kill_switch"],
      ["missing_port", "proxy_url"],
      ["extra_component", "proxy_url"],
    ] as const) {
      const error = {
        code: "invalid_request",
        message_key: "error.ipc.invalid_request",
        details: { field, rule },
      };
      expect(describeError(error)).not.toBe(t("error.ipc.invalid_request"));
      expect(errorTargetsField(error, field)).toBe(true);
      expect(errorTargetsField(error, "other")).toBe(false);
    }
  });

  test("maps search error keys and provider URL rules added for Phase 4", () => {
    const keys = [
      "error.search.invalid_query",
      "error.search.cancelled",
      "error.search.unavailable",
      "error.search.rate_limited",
      "error.search.provider_failed",
      "error.search.download_failed",
      "error.search.key_missing",
      "error.search.secret_unavailable",
    ] as const;
    for (const key of keys) {
      expect(errorMessageKey({ code: "provider_code", message_key: key, details: {} })).toBe(key);
    }
    const invalid = (field: string, rule: string) => ({
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field, rule },
    });
    expect(describeError(invalid("prowlarr_url", "scheme"))).toBe(
      "Only http:// and https:// addresses are supported.",
    );
    expect(describeError(invalid("torznab_url", "scheme"))).toBe(
      "Only http:// and https:// addresses are supported.",
    );
    expect(describeError(invalid("prowlarr_url", "query_or_fragment"))).toBe(
      "Remove the query string and fragment from this URL.",
    );
    expect(describeError(invalid("torznab_url", "required"))).toBe("This field is required.");
    expect(describeError(invalid("prowlarr_url", "host"))).toBe("Enter a host name.");
    expect(
      describeError({
        code: "search_invalid_query",
        message_key: "error.search.invalid_query",
        details: { field: "query", rule: "too_long" },
      }),
    ).toBe(t("error.rule.too_long"));
  });

  test("maps playback error keys and validation rules added for Phase 5", () => {
    const keys = [
      "error.playback.not_active",
      "error.playback.stream_failed",
      "error.playback.external_rejected",
      "error.playback.player_failed",
      "error.playback.external_launch_failed",
    ] as const;
    for (const key of keys) {
      expect(errorMessageKey({ code: "playback_code", message_key: key, details: {} })).toBe(key);
    }
    const invalid = (field: string, rule: string) => ({
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field, rule },
    });
    expect(describeError(invalid("file_index", "out_of_range"))).toBe(t("error.rule.out_of_range"));
    expect(describeError(invalid("file_index", "not_found"))).toBe(t("error.rule.not_found"));
    expect(describeError(invalid("file_index", "not_playable"))).toBe(t("error.rule.not_playable"));
    expect(describeError(invalid("track_id", "empty"))).toBe(t("error.rule.empty"));
    expect(describeError(invalid("track_id", "too_long"))).toBe(t("error.rule.too_long"));
    expect(describeError(invalid("track_id", "invalid_character"))).toBe(
      t("error.rule.invalid_character"),
    );
    expect(describeError(invalid("track_id", "unknown"))).toBe(t("error.rule.unknown"));
    expect(describeError(invalid("source", "invalid"))).toBe(t("error.rule.invalid"));
    expect(describeError(invalid("position_ms", "out_of_range"))).toBe(
      t("error.rule.out_of_range"),
    );
    expect(
      describeError({
        code: "playback_external_rejected",
        message_key: "error.playback.external_rejected",
        details: { rule: "incomplete_file" },
      }),
    ).toBe(t("error.rule.incomplete_file"));
    expect(
      describeError({
        code: "playback_external_rejected",
        message_key: "error.playback.external_rejected",
        details: { rule: "unsupported_platform" },
      }),
    ).toBe(t("error.rule.unsupported_platform"));
  });

  test("maps desktop shell error keys and validation rules added for Phase 6", () => {
    expect(
      errorMessageKey({
        code: "desktop_autostart_failed",
        message_key: "error.desktop.autostart_failed",
        details: { rule: "os_error" },
      }),
    ).toBe("error.desktop.autostart_failed");
    const ruleError = (rule: string) => ({
      code: "desktop_autostart_failed",
      message_key: "error.desktop.autostart_failed",
      details: { rule },
    });
    expect(describeError(ruleError("unavailable"))).toBe(t("error.rule.unavailable"));
    expect(describeError(ruleError("blocking_failed"))).toBe(
      "The background task could not be scheduled. Try again.",
    );
    expect(describeError(ruleError("os_error"))).toBe(t("error.rule.os_error"));
    expect(describeError(ruleError("flatpak"))).toBe(t("error.rule.flatpak"));

    const invalid = (field: string, rule: string) => ({
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field, rule },
    });
    for (const rule of ["control_chars", "separator", "extension", "unexpected"] as const) {
      expect(describeError(invalid("file", rule))).toBe(t(`error.rule.${rule}`));
      expect(describeError(invalid("file", rule))).not.toBe(t("error.ipc.invalid_request"));
    }
    expect(
      describeError({
        code: "invalid_magnet",
        message_key: "error.domain.invalid_magnet",
        details: { field: "source", rule: "scheme" },
      }),
    ).toBe(t("error.rule.scheme"));
  });

  test("maps update error keys and rules added for Phase 6", () => {
    const keys = [
      "error.update.unconfigured",
      "error.update.disabled",
      "error.update.unsupported",
      "error.update.check_failed",
      "error.update.download_failed",
      "error.update.install_failed",
      "error.update.cancelled",
      "error.update.busy",
      "error.update.not_ready",
    ] as const;
    for (const key of keys) {
      expect(errorMessageKey({ code: "update_code", message_key: key, details: {} })).toBe(key);
    }
    const rules = [
      "unconfigured",
      "unsupported",
      "disabled",
      "network",
      "timeout",
      "http",
      "invalid_response",
      "signature",
      "unsupported_format",
      "download_size",
      "interface_unsupported",
      "install",
      "busy",
      "not_ready",
      "cancelled",
    ] as const;
    for (const rule of rules) {
      const error = {
        code: "update_download_failed",
        message_key: "error.update.download_failed",
        details: { rule },
      };
      expect(describeError(error)).toBe(t(`error.rule.${rule}`));
      expect(describeError(error)).not.toBe(t("error.update.download_failed"));
    }
  });

  test("maps mobile error keys and permission rules added for Phase 7", () => {
    const keys = [
      "error.mobile.unsupported",
      "error.mobile.permission_failed",
      "error.mobile.unavailable",
    ] as const;
    for (const key of keys) {
      expect(errorMessageKey({ code: "mobile_code", message_key: key, details: {} })).toBe(key);
    }
    expect(
      describeError({
        code: "mobile_unsupported",
        message_key: "error.mobile.unsupported",
        details: { rule: "not_android" },
      }),
    ).toBe(t("error.mobile.unsupported"));
    expect(
      describeError({
        code: "mobile_unavailable",
        message_key: "error.mobile.unavailable",
        details: { rule: "controller" },
      }),
    ).toBe(t("error.mobile.unavailable"));
    const permission = (rule: string) => ({
      code: "mobile_permission_failed",
      message_key: "error.mobile.permission_failed",
      details: { rule },
    });
    expect(describeError(permission("busy"))).toBe(t("error.mobile.permission_busy"));
    expect(describeError(permission("busy"))).not.toBe(t("error.rule.busy"));
    expect(describeError(permission("rejected"))).toBe(t("error.mobile.permission_failed"));
    expect(describeError(permission("platform"))).toBe(t("error.mobile.permission_failed"));
  });

  test("normalizes unknown error shapes to the unavailable transport error", () => {
    expect(
      errorMessageKey({
        code: "invalid_request",
        message_key: "error.ipc.invalid_request",
        details: { field: 4 },
      }),
    ).toBe("error.ipc.unavailable");
    expect(errorMessageKey(new Error("boom"))).toBe("error.ipc.unavailable");
    expect(errorTargetsField(new Error("boom"), "field")).toBe(false);
  });
});
