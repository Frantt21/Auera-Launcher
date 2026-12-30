import { cubicOut } from "svelte/easing";

export function modalBackdrop(_node, { duration = 180 } = {}) {
  return {
    duration,
    easing: cubicOut,
    css: (t) => `background-color: rgba(0, 0, 0, ${0.55 * t});`,
  };
}

function panelStyle(u) {
  if (u === 0) return "transform: none;";
  return `transform: translateY(${18 * u}px) scale(${1 - 0.06 * u});`;
}

export function modalPanelIn(_node, { duration = 240 } = {}) {
  return {
    duration,
    easing: cubicOut,
    css: (_t, u) => panelStyle(u),
  };
}

export function modalPanelOut(_node, { duration = 200 } = {}) {
  return {
    duration,
    easing: cubicOut,
    css: (t, u) => `${panelStyle(u)} opacity: ${t};`,
  };
}
