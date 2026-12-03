import { describe, expect, it } from "vitest";
import { distanceFromBottom, isNearBottom, NEAR_BOTTOM_PX, resolveScrollState } from "./autoScroll";

describe("autoScroll", () => {
  it("computes distance from bottom and clamps negative sub-pixel differences", () => {
    expect(distanceFromBottom({ scrollTop: 500, scrollHeight: 1000, clientHeight: 500 })).toBe(0);
    expect(distanceFromBottom({ scrollTop: 500.6, scrollHeight: 1000, clientHeight: 500 })).toBe(0);
    expect(distanceFromBottom({ scrollTop: 300, scrollHeight: 1000, clientHeight: 500 })).toBe(200);
  });

  it("treats distances within threshold (including fractional DPI) as near bottom", () => {
    expect(isNearBottom({ scrollTop: 452, scrollHeight: 1000, clientHeight: 500 })).toBe(true);
    expect(isNearBottom({ scrollTop: 452.4, scrollHeight: 1000, clientHeight: 500 })).toBe(true);
    expect(isNearBottom({ scrollTop: 451.5, scrollHeight: 1000, clientHeight: 500 })).toBe(false);
    expect(NEAR_BOTTOM_PX).toBe(48);
  });

  it("detaches auto-scroll and shows button when user scrolls up away from bottom", () => {
    expect(
      resolveScrollState({
        scrollTop: 350,
        scrollHeight: 1200,
        clientHeight: 600,
        autoScroll: true,
        programmatic: false,
        lastScrollTop: 600,
      }),
    ).toEqual({ autoScroll: false, showButton: true });
  });

  it("does not falsely detach during programmatic downward scroll frames", () => {
    expect(
      resolveScrollState({
        scrollTop: 500,
        scrollHeight: 1200,
        clientHeight: 600,
        autoScroll: true,
        programmatic: true,
        lastScrollTop: 420,
      }),
    ).toEqual({ autoScroll: true, showButton: false });
  });

  it("detaches immediately if user scrolls up even while programmatic flag is set", () => {
    expect(
      resolveScrollState({
        scrollTop: 400,
        scrollHeight: 1200,
        clientHeight: 600,
        autoScroll: true,
        programmatic: true,
        lastScrollTop: 500,
      }),
    ).toEqual({ autoScroll: false, showButton: true });
  });

  it("re-attaches auto-scroll and hides button once scrolled back near bottom", () => {
    expect(
      resolveScrollState({
        scrollTop: 570,
        scrollHeight: 1200,
        clientHeight: 600,
        autoScroll: false,
        programmatic: false,
        lastScrollTop: 400,
      }),
    ).toEqual({ autoScroll: true, showButton: false });
  });
});
