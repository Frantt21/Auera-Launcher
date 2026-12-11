import { invoke } from "@tauri-apps/api/core";

let buffer = [];
let timer = 0;
let seq = 0;

export function describeElement(target) {
  if (!(target instanceof Element)) return "none";
  const parts = [target.tagName.toLowerCase()];
  const game = target.dataset?.gameId;
  if (game) parts.push(`game=${game}`);
  if (typeof target.className === "string" && target.className) {
    parts.push(`class=${target.className.split(/\s+/).slice(0, 3).join(".")}`);
  }
  const label = target.getAttribute?.("aria-label") ?? target.textContent?.trim().slice(0, 28);
  if (label) parts.push(`label=${label.replace(/\s+/g, " ")}`);
  return parts.join(" ");
}

export function navLogNow() {
  flush();
}

export function navLog(event, detail = "", target = null) {
  const line = `${performance.now().toFixed(0)}ms #${++seq} ${event}`
    + (target ? ` [${describeElement(target)}]` : "")
    + (detail ? ` ${detail}` : "");
  console.log("[nav]", line);
  buffer.push(line);
  if (!timer) timer = setTimeout(flush, 160);
}

function flush() {
  timer = 0;
  if (!buffer.length) return;
  const lines = buffer.splice(0).join("\n");
  invoke("nav_log", { lines }).catch(() => {});
}
