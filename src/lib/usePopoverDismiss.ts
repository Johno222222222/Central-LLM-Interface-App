import { useEffect, useRef, type RefObject } from "react";

export function usePopoverDismiss(
  refs: Array<RefObject<HTMLElement | null>>,
  open: boolean,
  onClose: () => void,
  allowNestedPortal = false,
) {
  const refsRef = useRef(refs);
  const closeRef = useRef(onClose);
  useEffect(() => {
    refsRef.current = refs;
    closeRef.current = onClose;
  });

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (!target) return;
      if (refsRef.current.some((ref) => ref.current && ref.current.contains(target))) {
        return;
      }
      if (allowNestedPortal && target instanceof Element && target.closest("[data-nested-popover='true']")) {
        return;
      }
      closeRef.current();
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") closeRef.current();
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open, allowNestedPortal]);
}
