import { useEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";

export function useMarquee(selected: Set<string>, select: (paths: Set<string>) => void) {
  const [box, setBox] = useState<React.CSSProperties>();
  const cleanup = useRef<() => void>(() => {});
  const suppressClick = useRef(false);
  useEffect(() => () => cleanup.current(), []);

  function onMouseDown(event: ReactMouseEvent<HTMLDivElement>) {
    if (event.button !== 0) return;
    cleanup.current();
    suppressClick.current = false;
    const target = event.target as Element;
    if (target.closest("input, label, button, svg, img, h2, [data-tooltip]")) return;
    const item = target.closest<HTMLElement>("[data-browse-item]");
    if (item && selected.has(item.dataset.browseItem!)) return;
    const pane = event.currentTarget;
    const bounds = pane.getBoundingClientRect();
    if (event.clientX >= bounds.left + pane.clientWidth) return;
    const startX = event.clientX - bounds.left;
    const startY = event.clientY - bounds.top + pane.scrollTop;
    const additive = event.ctrlKey;
    let pointerX = event.clientX;
    let pointerY = event.clientY;
    let frame = 0;
    let dragging = false;

    function update() {
      cancelAnimationFrame(frame);
      const speed = pointerY < bounds.top + 24 ? -12 : pointerY > bounds.bottom - 24 ? 12 : 0;
      const before = pane.scrollTop;
      if (speed) pane.scrollTop += speed;
      if (before !== pane.scrollTop) frame = requestAnimationFrame(update);
      const x = Math.max(0, Math.min(pointerX - bounds.left, pane.clientWidth));
      const y = Math.max(0, Math.min(pointerY - bounds.top, pane.clientHeight)) + pane.scrollTop;
      const left = Math.min(startX, x);
      const top = Math.min(startY, y);
      const width = Math.abs(x - startX);
      const height = Math.abs(y - startY);
      setBox({ left, top, width, height });
      const paths = new Set(additive ? selected : []);
      for (const row of pane.querySelectorAll<HTMLElement>("[data-browse-item]")) {
        const rect = row.getBoundingClientRect();
        const rowTop = rect.top - bounds.top + pane.scrollTop;
        if (rect.left - bounds.left <= left + width && rect.right - bounds.left >= left &&
            rowTop <= top + height && rowTop + rect.height >= top &&
            !row.querySelector("input:disabled")) {
          paths.add(row.dataset.browseItem!);
        }
      }
      select(paths);
    }

    function move(next: MouseEvent) {
      pointerX = next.clientX;
      pointerY = next.clientY;
      if (!dragging && Math.hypot(pointerX - event.clientX, pointerY - event.clientY) < 4) return;
      dragging = true;
      suppressClick.current = true;
      update();
    }
    function finish() {
      cleanup.current();
      setBox(undefined);
    }
    function cancel() {
      if (dragging) select(selected);
      finish();
    }
    function keyDown(key: KeyboardEvent) {
      if (key.key !== "Escape") return;
      key.preventDefault();
      key.stopPropagation();
      cancel();
    }
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", finish);
    window.addEventListener("blur", cancel);
    window.addEventListener("keydown", keyDown, true);
    cleanup.current = () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", finish);
      window.removeEventListener("blur", cancel);
      window.removeEventListener("keydown", keyDown, true);
      cleanup.current = () => {};
    };
  }

  function onClickCapture(event: ReactMouseEvent) {
    if (!suppressClick.current || !event.detail) return;
    suppressClick.current = false;
    event.stopPropagation();
    event.preventDefault();
  }
  return { box, onMouseDown, onClickCapture };
}
