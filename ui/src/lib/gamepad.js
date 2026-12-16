import { navLog } from "./navlog";

const SELECTOR = [
  "button:not([disabled])",
  "input:not([disabled])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  "a[href]",
  "[tabindex]:not([tabindex='-1'])",
  ".game-card",
].join(",");

const DIRECTIONS = {
  up: [0, -1],
  down: [0, 1],
  left: [-1, 0],
  right: [1, 0],
};

export function isVisible(el) {
  if (!el || !(el instanceof Element)) return false;
  if (el.closest("[inert], [aria-hidden='true']")) return false;
  if (typeof el.checkVisibility === "function") {
    if (!el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) return false;
  }
  const rect = el.getBoundingClientRect();
  if (rect.width < 2 || rect.height < 2) return false;
  const style = getComputedStyle(el);
  return style.display !== "none" && style.visibility !== "hidden" && Number(style.opacity) > 0.05;
}

export function focusables(root) {
  if (!root) return [];
  return [...root.querySelectorAll(SELECTOR)].filter(
    (el) => !el.disabled && !el.hasAttribute("data-gamepad-skip") && isVisible(el),
  );
}

export function currentFocus(root) {
  const active = document.activeElement;
  if (!active || active === document.body || !root?.contains(active)) return null;
  return isVisible(active) ? active : null;
}

export function focusElement(el) {
  if (!el) return null;
  const previous = document.querySelector(".gp-focus");
  if (previous && previous !== el) {
    previous.classList.remove("gp-focus");
    previous.dispatchEvent(new MouseEvent("mouseleave"));
  }
  el.classList.add("gp-focus");
  el.focus({ preventScroll: true });
  const scrollStarted = performance.now();
  el.scrollIntoView({ block: "nearest", inline: "nearest" });
  navLog("focus-element", `scroll=${(performance.now() - scrollStarted).toFixed(1)}ms`, el);
  el.dispatchEvent(new MouseEvent("mouseenter"));
  return el;
}

export function focusInitial(root, view = "library") {
  if (!root) return null;
  if (view === "library") {
    const card = root.querySelector(".game-card");
    if (card && isVisible(card)) return focusElement(card);
  }
  if (view === "detail" || view === "settings") {
    const content = root.querySelector(".content");
    const first = content ? focusables(content)[0] : null;
    if (first) return focusElement(first);
  }
  const first = focusables(root)[0];
  return first ? focusElement(first) : null;
}

export function ensureFocus(root, view = "library") {
  return currentFocus(root) ?? focusInitial(root, view);
}

export function navigate(direction, root, view = "library") {
  const current = currentFocus(root);
  if (!current) return focusInitial(root, view);
  const vector = DIRECTIONS[direction];
  if (!vector) return current;
  const [ux, uy] = vector;
  const origin = current.getBoundingClientRect();
  const x = origin.left + origin.width / 2;
  const y = origin.top + origin.height / 2;
  let best = null;
  let bestScore = Infinity;
  for (const candidate of focusables(root)) {
    if (candidate === current) continue;
    const rect = candidate.getBoundingClientRect();
    const dx = rect.left + rect.width / 2 - x;
    const dy = rect.top + rect.height / 2 - y;
    const forward = dx * ux + dy * uy;
    if (forward <= 4) continue;
    const lateral = Math.abs(dx * uy - dy * ux);
    const score = forward + lateral * 2.5;
    if (score < bestScore) {
      best = candidate;
      bestScore = score;
    }
  }
  return best ? focusElement(best) : current;
}

export function clearFocus() {
  for (const el of document.querySelectorAll(".gp-focus")) el.classList.remove("gp-focus");
}
