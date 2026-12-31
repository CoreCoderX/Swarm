import "@testing-library/jest-dom/vitest";

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, test, vi } from "vitest";

import { t } from "#lib/i18n/index.svelte.ts";
import type { AppError, ThirdPartyNoticesDto } from "#lib/ipc/index.ts";

import AboutSection from "./AboutSection.svelte";

function deferred<T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason: unknown) => void;
} {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

afterEach(() => {
  cleanup();
});

describe("AboutSection", () => {
  test("renders notices as text, including hostile markup", async () => {
    const hostile = `<script>window.__swarmNoticesXss = 1</script>
<img src=x onerror="window.__swarmNoticesXss = 2">
Swarm third-party notices fixture`;
    const loadNotices = vi.fn<() => Promise<ThirdPartyNoticesDto>>(() =>
      Promise.resolve({ version: "0.1.0", text: hostile }),
    );
    const { container } = render(AboutSection, { props: { loadNotices } });

    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: t("settings.about.open") }));

    await waitFor(() => {
      expect(screen.getByTestId("about-version")).toHaveTextContent(
        t("settings.about.version", { version: "0.1.0" }),
      );
    });
    const noticesView = screen.getByRole("textbox", { name: t("settings.about.noticesLabel") });
    expect(noticesView).toHaveValue(hostile);
    expect(noticesView).toHaveAttribute("readonly");
    expect(container.querySelector("script")).toBeNull();
    expect(container.querySelector("img")).toBeNull();
    expect(loadNotices).toHaveBeenCalledTimes(1);

    await fireEvent.click(screen.getByText(t("settings.about.close")));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: t("settings.about.open") }));
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    expect(loadNotices).toHaveBeenCalledTimes(1);
  });

  test("shows loading, an error with retry, and recovers on a second load", async () => {
    const pending = deferred<ThirdPartyNoticesDto>();
    const failure: AppError = {
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    };
    const loadNotices = vi
      .fn<() => Promise<ThirdPartyNoticesDto>>()
      .mockReturnValueOnce(pending.promise);
    render(AboutSection, { props: { loadNotices } });

    await fireEvent.click(screen.getByRole("button", { name: t("settings.about.open") }));
    expect(screen.getByTestId("about-loading")).toHaveTextContent(t("settings.about.loading"));

    pending.reject(failure);
    await waitFor(() => {
      expect(screen.getByTestId("about-error")).toHaveTextContent(t("error.ipc.unavailable"));
    });

    loadNotices.mockResolvedValueOnce({ version: "0.1.0", text: "recovers" });
    await fireEvent.click(screen.getByRole("button", { name: t("settings.retry") }));

    await waitFor(() => {
      expect(screen.getByTestId("about-version")).toHaveTextContent("Swarm 0.1.0");
    });
    expect(screen.getByRole("textbox", { name: t("settings.about.noticesLabel") })).toHaveValue(
      "recovers",
    );
    expect(loadNotices).toHaveBeenCalledTimes(2);
  });
});
