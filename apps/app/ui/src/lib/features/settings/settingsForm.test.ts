import { describe, expect, test } from "vitest";

import type { AppError } from "#lib/ipc/index.ts";

import {
  ADVANCED_FIELD_MAP,
  APPEARANCE_FIELD_MAP,
  BITTORRENT_FIELD_MAP,
  COMPLETION_FIELD_MAP,
  CONNECTION_FIELD_MAP,
  LABEL_FIELD_MAP,
  PATHS_FIELD_MAP,
  QUEUE_FIELD_MAP,
  SEEDING_FIELD_MAP,
  SPEED_FIELD_MAP,
  WATCH_FIELD_MAP,
  errorTextProps,
  fieldErrorsFor,
  formatOptionalNumber,
  optionalText,
  parseInteger,
  parseOptionalInteger,
  parseOptionalNumber,
  splitArgs,
  unmappedError,
} from "./settingsForm.ts";

function apiError(field: string, rule: string): AppError {
  return {
    code: "invalid_request",
    message_key: "error.ipc.invalid_request",
    details: { field, rule },
  };
}

describe("settings form parsing", () => {
  test("parses optional integers and treats empty input as null", () => {
    expect(parseOptionalInteger("")).toEqual({ ok: true, value: null });
    expect(parseOptionalInteger("   ")).toEqual({ ok: true, value: null });
    expect(parseOptionalInteger("42")).toEqual({ ok: true, value: 42 });
    expect(parseOptionalInteger(" -7 ")).toEqual({ ok: true, value: -7 });
    expect(parseOptionalInteger("+3")).toEqual({ ok: true, value: 3 });
    expect(parseOptionalInteger("1.5")).toEqual({ ok: false });
    expect(parseOptionalInteger("1e3")).toEqual({ ok: false });
    expect(parseOptionalInteger("abc")).toEqual({ ok: false });
    expect(parseOptionalInteger("9007199254740992")).toEqual({ ok: false });
  });

  test("requires a value for required integers", () => {
    expect(parseInteger("")).toEqual({ ok: false });
    expect(parseInteger("   ")).toEqual({ ok: false });
    expect(parseInteger("0")).toEqual({ ok: true, value: 0 });
    expect(parseInteger("12")).toEqual({ ok: true, value: 12 });
    expect(parseInteger("12px")).toEqual({ ok: false });
  });

  test("parses optional decimals and rejects non-decimal forms", () => {
    expect(parseOptionalNumber("")).toEqual({ ok: true, value: null });
    expect(parseOptionalNumber("1.5")).toEqual({ ok: true, value: 1.5 });
    expect(parseOptionalNumber(".5")).toEqual({ ok: true, value: 0.5 });
    expect(parseOptionalNumber("2.")).toEqual({ ok: true, value: 2 });
    expect(parseOptionalNumber("-0.25")).toEqual({ ok: true, value: -0.25 });
    expect(parseOptionalNumber("abc")).toEqual({ ok: false });
    expect(parseOptionalNumber("1e3")).toEqual({ ok: false });
    expect(parseOptionalNumber("0x10")).toEqual({ ok: false });
  });

  test("formats optional numbers for text fields", () => {
    expect(formatOptionalNumber(null)).toBe("");
    expect(formatOptionalNumber(undefined)).toBe("");
    expect(formatOptionalNumber(0)).toBe("0");
    expect(formatOptionalNumber(688128)).toBe("688128");
  });

  test("sends empty optional text as null and keeps other input intact", () => {
    expect(optionalText("")).toBeNull();
    expect(optionalText("   ")).toBeNull();
    expect(optionalText(" eth0 ")).toBe(" eth0 ");
    expect(optionalText("/downloads")).toBe("/downloads");
  });

  test("splits whitespace-separated program arguments", () => {
    expect(splitArgs("")).toEqual([]);
    expect(splitArgs("   ")).toEqual([]);
    expect(splitArgs("--flag value")).toEqual(["--flag", "value"]);
    expect(splitArgs("a  b\tc\n")).toEqual(["a", "b", "c"]);
  });

  test("builds an errorText prop only when a message is present", () => {
    expect(errorTextProps(undefined)).toEqual({});
    expect(errorTextProps("Invalid")).toEqual({ errorText: "Invalid" });
  });
});

describe("settings field error mapping", () => {
  test("maps a backend field to localized inline messages", () => {
    expect(fieldErrorsFor(apiError("listen_port", "out_of_range"), CONNECTION_FIELD_MAP)).toEqual({
      listenPort: "Value is out of range.",
    });
    expect(
      fieldErrorsFor(apiError("bind_device_name", "whitespace"), CONNECTION_FIELD_MAP),
    ).toEqual({
      bindDeviceName: "Remove spaces from this value.",
    });
    expect(
      fieldErrorsFor(apiError("kill_switch", "interface_required"), CONNECTION_FIELD_MAP),
    ).toEqual({
      killSwitch: "Select a network interface to use the kill switch.",
    });
    expect(fieldErrorsFor(apiError("proxy_url", "scheme"), CONNECTION_FIELD_MAP)).toEqual({
      proxyUrl: "Only socks5:// and socks5h:// addresses are supported.",
    });
  });

  test("maps ambiguous speed limit fields to both normal and alternate inputs", () => {
    expect(fieldErrorsFor(apiError("download_bps", "out_of_range"), SPEED_FIELD_MAP)).toEqual({
      normalDownload: "Value is out of range.",
      alternateDownload: "Value is out of range.",
    });
    expect(fieldErrorsFor(apiError("upload_bps", "out_of_range"), SPEED_FIELD_MAP)).toEqual({
      normalUpload: "Value is out of range.",
      alternateUpload: "Value is out of range.",
    });
    expect(fieldErrorsFor(apiError("days", "empty"), SPEED_FIELD_MAP)).toEqual({
      days: "This field is required.",
    });
  });

  test("keeps section-level errors only for unmapped failures", () => {
    const mapped = fieldErrorsFor(apiError("listen_port", "out_of_range"), CONNECTION_FIELD_MAP);
    expect(mapped).toEqual({ listenPort: "Value is out of range." });
    expect(unmappedError(apiError("listen_port", "out_of_range"), mapped)).toBe("");
    const unmapped = fieldErrorsFor(apiError("network", "invalid"), CONNECTION_FIELD_MAP);
    expect(unmapped).toEqual({});
    expect(unmappedError(apiError("network", "invalid"), unmapped)).toBe("Value is not valid.");
  });

  test("ignores missing, unknown, and null errors", () => {
    expect(fieldErrorsFor(null, QUEUE_FIELD_MAP)).toEqual({});
    expect(
      fieldErrorsFor(
        { code: "invalid_request", message_key: "error.ipc.invalid_request", details: {} },
        QUEUE_FIELD_MAP,
      ),
    ).toEqual({});
    expect(fieldErrorsFor(apiError("unknown", "invalid"), QUEUE_FIELD_MAP)).toEqual({});
  });

  test("covers the remaining settings sections", () => {
    expect(fieldErrorsFor(apiError("enable_upnp", "invalid"), BITTORRENT_FIELD_MAP)).toEqual({
      enableUpnp: "Value is not valid.",
    });
    expect(fieldErrorsFor(apiError("max_active_seeds", "zero"), QUEUE_FIELD_MAP)).toEqual({
      maxActiveSeeds: "Must be greater than zero.",
    });
    expect(fieldErrorsFor(apiError("time_minutes", "zero"), SEEDING_FIELD_MAP)).toEqual({
      timeMinutes: "Must be greater than zero.",
    });
    expect(fieldErrorsFor(apiError("action", "invalid"), SEEDING_FIELD_MAP)).toEqual({
      action: "Value is not valid.",
    });
    expect(fieldErrorsFor(apiError("program", "empty"), COMPLETION_FIELD_MAP)).toEqual({
      program: "This field is required.",
    });
    expect(fieldErrorsFor(apiError("args", "invalid"), COMPLETION_FIELD_MAP)).toEqual({
      args: "Value is not valid.",
    });
    expect(fieldErrorsFor(apiError("download_root", "invalid_root"), PATHS_FIELD_MAP)).toEqual({
      downloadRoot: "Enter an absolute folder path without '..' segments.",
    });
    expect(
      fieldErrorsFor(apiError("watch_output_folder", "invalid_root"), WATCH_FIELD_MAP),
    ).toEqual({
      watchOutput: "Enter an absolute folder path without '..' segments.",
    });
    expect(fieldErrorsFor(apiError("theme", "invalid"), APPEARANCE_FIELD_MAP)).toEqual({
      theme: "Value is not valid.",
    });
    expect(
      fieldErrorsFor(
        apiError("max_pending_incoming_handshake_checks", "out_of_range"),
        ADVANCED_FIELD_MAP,
      ),
    ).toEqual({
      handshakes: "Value is out of range.",
    });
    expect(fieldErrorsFor(apiError("label", "empty"), LABEL_FIELD_MAP)).toEqual({
      labels: "This field is required.",
    });
  });
});
