export const NEAR_BOTTOM_PX = 48;

export interface ScrollMetrics {
  scrollTop: number;
  scrollHeight: number;
  clientHeight: number;
}

export function distanceFromBottom(metrics: ScrollMetrics): number {
  return Math.max(0, metrics.scrollHeight - metrics.scrollTop - metrics.clientHeight);
}

export function isNearBottom(metrics: ScrollMetrics, threshold = NEAR_BOTTOM_PX): boolean {
  return distanceFromBottom(metrics) <= threshold;
}

/**
 * Resolve whether auto-scroll should remain attached and whether the floating
 * jump-to-bottom control should be shown after a scroll event.
 */
export function resolveScrollState(
  input: ScrollMetrics & {
    autoScroll: boolean;
    programmatic: boolean;
    lastScrollTop: number;
    threshold?: number;
  },
): { autoScroll: boolean; showButton: boolean } {
  const threshold = input.threshold ?? NEAR_BOTTOM_PX;
  const dist = distanceFromBottom(input);
  if (dist <= threshold) {
    return { autoScroll: true, showButton: false };
  }
  if (input.programmatic && input.scrollTop >= input.lastScrollTop - 2) {
    return {
      autoScroll: input.autoScroll,
      showButton: !input.autoScroll && dist > threshold,
    };
  }
  return { autoScroll: false, showButton: true };
}
