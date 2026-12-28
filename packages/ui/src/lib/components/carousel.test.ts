import { createRawSnippet } from "svelte";
import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";

import { Carousel, CarouselItem, type CarouselSlide } from "../index.js";

const slides: CarouselSlide[] = [
  {
    id: "big-buck-bunny",
    title: "Big Buck Bunny",
    supporting: "Blender Foundation · 2008",
    icon: "play_arrow",
    actionLabel: "Open details",
  },
  {
    id: "sintel",
    title: "Sintel",
    supporting: "Blender Foundation · 2010",
    icon: "play_arrow",
  },
  { id: "tears-of-steel", title: "Tears of Steel" },
];

function renderCarousel(
  overrides: { loop?: boolean; slides?: readonly CarouselSlide[]; dir?: "ltr" | "rtl" } = {},
) {
  const onaction = vi.fn();
  const wrapper = document.createElement("div");
  wrapper.dir = overrides.dir ?? "ltr";
  document.body.append(wrapper);
  const view = render(
    Carousel,
    {
      props: {
        label: "Featured open movies",
        previousLabel: "Previous slide",
        nextLabel: "Next slide",
        slides: overrides.slides ?? slides,
        loop: overrides.loop ?? false,
        onaction,
      },
    },
    { baseElement: wrapper },
  );
  return { ...view, onaction, wrapper };
}

type InertElement = HTMLElement & { inert: boolean };

function slideItems(): InertElement[] {
  return Array.from(document.querySelectorAll<InertElement>(".carousel__slide"));
}

function isInert(element: HTMLElement): boolean {
  return (element as InertElement).inert === true || element.hasAttribute("inert");
}

describe("Carousel", () => {
  it("renders a labelled carousel with inert inactive slides and controls", () => {
    const { wrapper } = renderCarousel();
    const carousel = screen.getByRole("region", { name: "Featured open movies" });
    expect(carousel).toHaveAttribute("aria-roledescription", "carousel");

    const items = slideItems();
    expect(items).toHaveLength(3);
    expect(isInert(items[0] as HTMLElement)).toBe(false);
    expect(isInert(items[1] as HTMLElement)).toBe(true);
    expect(isInert(items[2] as HTMLElement)).toBe(true);
    expect(items.every((item) => !item.hasAttribute("aria-hidden"))).toBe(true);
    expect(screen.getByRole("heading", { level: 3, name: "Big Buck Bunny" })).toBeInTheDocument();
    expect(screen.getByText("Blender Foundation · 2008")).toBeInTheDocument();
    expect(screen.getByText("1 / 3")).toHaveAttribute("aria-live", "polite");
    expect(screen.getByRole("button", { name: "Previous slide" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Next slide" })).toBeEnabled();
    wrapper.remove();
  });

  it("advances and reverses slides with buttons and stops at the edges without loop", async () => {
    const { onaction, wrapper } = renderCarousel();
    const next = screen.getByRole("button", { name: "Next slide" });
    const previous = screen.getByRole("button", { name: "Previous slide" });

    await fireEvent.click(screen.getByRole("button", { name: "Open details" }));
    expect(onaction).toHaveBeenCalledTimes(1);
    expect(onaction).toHaveBeenLastCalledWith(slides[0]);

    await fireEvent.click(next);
    expect(screen.getByText("2 / 3")).toBeInTheDocument();
    const moved = slideItems();
    expect(isInert(moved[0] as HTMLElement)).toBe(true);
    expect(isInert(moved[1] as HTMLElement)).toBe(false);
    expect(isInert(moved[2] as HTMLElement)).toBe(true);
    expect(previous).toBeEnabled();

    await fireEvent.click(next);
    expect(screen.getByText("3 / 3")).toBeInTheDocument();
    expect(next).toBeDisabled();
    await fireEvent.click(next);
    expect(screen.getByText("3 / 3")).toBeInTheDocument();

    await fireEvent.click(previous);
    expect(screen.getByText("2 / 3")).toBeInTheDocument();
    await fireEvent.click(previous);
    await fireEvent.click(previous);
    expect(screen.getByText("1 / 3")).toBeInTheDocument();
    wrapper.remove();
  });

  it("wraps in both directions when loop is enabled", async () => {
    const { wrapper } = renderCarousel({ loop: true });
    const next = screen.getByRole("button", { name: "Next slide" });
    const previous = screen.getByRole("button", { name: "Previous slide" });
    expect(previous).toBeEnabled();
    await fireEvent.click(previous);
    expect(screen.getByText("3 / 3")).toBeInTheDocument();
    await fireEvent.click(next);
    expect(screen.getByText("1 / 3")).toBeInTheDocument();
    wrapper.remove();
  });

  it("handles arrow, Home, and End keys while focus is inside and flips arrows in RTL", async () => {
    const { wrapper } = renderCarousel();
    const next = screen.getByRole("button", { name: "Next slide" });
    next.focus();
    await fireEvent.keyDown(next, { key: "ArrowRight" });
    expect(screen.getByText("2 / 3")).toBeInTheDocument();
    await fireEvent.keyDown(next, { key: "ArrowLeft" });
    expect(screen.getByText("1 / 3")).toBeInTheDocument();
    await fireEvent.keyDown(next, { key: "End" });
    expect(screen.getByText("3 / 3")).toBeInTheDocument();
    await fireEvent.keyDown(next, { key: "Home" });
    expect(screen.getByText("1 / 3")).toBeInTheDocument();
    await fireEvent.keyDown(next, { key: "ArrowRight", ctrlKey: true });
    expect(screen.getByText("1 / 3")).toBeInTheDocument();
    wrapper.remove();

    const rtl = renderCarousel({ dir: "rtl" });
    const rtlNext = screen.getByRole("button", { name: "Next slide" });
    rtlNext.focus();
    await fireEvent.keyDown(rtlNext, { key: "ArrowLeft" });
    expect(screen.getByText("2 / 3")).toBeInTheDocument();
    await fireEvent.keyDown(rtlNext, { key: "ArrowRight" });
    expect(screen.getByText("1 / 3")).toBeInTheDocument();
    await fireEvent.keyDown(rtlNext, { key: "ArrowLeft" });
    await fireEvent.keyDown(rtlNext, { key: "ArrowLeft" });
    expect(screen.getByText("3 / 3")).toBeInTheDocument();
    rtl.wrapper.remove();
  });

  it("renders an empty carousel safely", () => {
    const { wrapper } = renderCarousel({ slides: [] });
    expect(screen.getByText("0 / 0")).toBeInTheDocument();
    expect(slideItems()).toHaveLength(0);
    expect(screen.getByRole("button", { name: "Previous slide" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Next slide" })).toBeDisabled();
    wrapper.remove();
  });
});

describe("CarouselItem", () => {
  it("renders media, text, content and an optional action", async () => {
    const onaction = vi.fn();
    const view = render(CarouselItem, {
      props: {
        title: "Tears of Steel",
        supporting: "Blender Foundation · 2012",
        icon: "play_arrow",
        actionLabel: "Play feature",
        onaction,
        children: createRawSnippet(() => ({ render: () => "<span>Science fiction short</span>" })),
      },
    });
    expect(screen.getByRole("heading", { level: 3, name: "Tears of Steel" })).toBeInTheDocument();
    expect(screen.getByText("Science fiction short")).toBeInTheDocument();
    expect(view.container.querySelector(".carousel-item__media")).toHaveAttribute(
      "aria-hidden",
      "true",
    );
    await fireEvent.click(screen.getByRole("button", { name: "Play feature" }));
    expect(onaction).toHaveBeenCalledTimes(1);
    view.unmount();

    const passive = render(CarouselItem, {
      props: { title: "Sintel", actionLabel: "Play feature" },
    });
    expect(screen.queryByRole("button", { name: "Play feature" })).toBeNull();
    expect(passive.container.querySelector(".carousel-item__media")).toBeNull();
  });
});
