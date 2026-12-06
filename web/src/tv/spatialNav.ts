/**
 * Remote-control focus for the TV mode: arrow keys move focus to the nearest focusable element
 * in that direction, OK/Enter activates it, and Back goes back.
 *
 * TV browsers and remotes send different keys: Android TV and Fire TV send arrow keys,
 * Enter and Escape/Backspace; Samsung Tizen sends key code 10009 for Back, LG webOS 461.
 */

export type Direction = "up" | "down" | "left" | "right";

export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** Elements the remote can reach. */
export const FOCUSABLE = "[data-tv-focus]";

export function directionFor(e: Pick<KeyboardEvent, "key" | "keyCode">): Direction | null {
  switch (e.key) {
    case "ArrowUp":
    case "Up":
      return "up";
    case "ArrowDown":
    case "Down":
      return "down";
    case "ArrowLeft":
    case "Left":
      return "left";
    case "ArrowRight":
    case "Right":
      return "right";
  }
  return null;
}

/** Back on TV remotes, plus Escape and Backspace on keyboards. */
export function isBack(e: Pick<KeyboardEvent, "key" | "keyCode">): boolean {
  return (
    e.key === "Escape" ||
    e.key === "Backspace" ||
    e.key === "GoBack" ||
    e.key === "BrowserBack" ||
    e.keyCode === 10009 ||
    e.keyCode === 461
  );
}

/**
 * Picks the candidate the remote should move to: it must lie in the direction pressed, and
 * elements lined up with the current one (overlapping sideways) come first, so focus stays in
 * its row or column; among them the closest wins. `null` when nothing lies that way.
 */
export function nearest(from: Box, candidates: Box[], dir: Direction): number | null {
  const cx = (b: Box) => (b.left + b.right) / 2;
  const cy = (b: Box) => (b.top + b.bottom) / 2;
  let best: number | null = null;
  let bestScore = Number.POSITIVE_INFINITY;
  candidates.forEach((to, index) => {
    let along: number;
    let across: number;
    // Edges with a small tolerance, so items that touch or overlap slightly still count.
    switch (dir) {
      case "right":
        along = to.left - from.right;
        if (cx(to) <= cx(from) || along < -((from.right - from.left) / 2)) return;
        across = overlapGap(from.top, from.bottom, to.top, to.bottom);
        break;
      case "left":
        along = from.left - to.right;
        if (cx(to) >= cx(from) || along < -((from.right - from.left) / 2)) return;
        across = overlapGap(from.top, from.bottom, to.top, to.bottom);
        break;
      case "down":
        along = to.top - from.bottom;
        if (cy(to) <= cy(from) || along < -((from.bottom - from.top) / 2)) return;
        across = overlapGap(from.left, from.right, to.left, to.right);
        break;
      case "up":
        along = from.top - to.bottom;
        if (cy(to) >= cy(from) || along < -((from.bottom - from.top) / 2)) return;
        across = overlapGap(from.left, from.right, to.left, to.right);
        break;
    }
    const score = (across > 0 ? 1e6 : 0) + Math.max(0, along) + across * 3;
    if (score < bestScore) {
      bestScore = score;
      best = index;
    }
  });
  return best;
}

/** 0 when the two ranges overlap, otherwise the gap between them. */
function overlapGap(a1: number, a2: number, b1: number, b2: number): number {
  if (b2 < a1) return a1 - b2;
  if (b1 > a2) return b1 - a2;
  return 0;
}

function box(el: Element): Box {
  const r = el.getBoundingClientRect();
  return { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
}

function visible(el: HTMLElement): boolean {
  if (el.hasAttribute("disabled") || el.getAttribute("aria-hidden") === "true") return false;
  const r = el.getBoundingClientRect();
  return r.width > 0 && r.height > 0;
}

/** Moves focus from the focused element (or the first one) in `dir`. Returns the new element. */
export function moveFocus(root: ParentNode, dir: Direction): HTMLElement | null {
  const all = [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(visible);
  if (all.length === 0) return null;
  const current = document.activeElement as HTMLElement | null;
  if (!current || !all.includes(current)) {
    focusElement(all[0]);
    return all[0];
  }
  // Within a row the next card may be scrolled out of view, so use layout boxes, not the viewport.
  const others = all.filter((el) => el !== current);
  const index = nearest(box(current), others.map(box), dir);
  if (index === null) return null;
  focusElement(others[index]);
  return others[index];
}

export function focusElement(el: HTMLElement) {
  el.focus({ preventScroll: true });
  el.scrollIntoView?.({ block: "nearest", inline: "nearest", behavior: "smooth" });
}

/** Focuses the first focusable element under `root` (on a new screen). */
export function focusFirst(root: ParentNode | null | undefined) {
  if (!root) return;
  const first = [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].find(visible);
  if (first) focusElement(first);
}
