import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

export { invoke, listen, getCurrentWindow };

export function mediaUrl(base, path, width = 0) {
  const q = encodeURIComponent(path);
  return width > 0 ? `${base}/media?path=${q}&w=${width}` : `${base}/media?path=${q}`;
}

// Pide la miniatura antes de pedir la URL: así el protocolo solo lee caché.
const warmed = new Map();
const ready = new Set();

export function warmMedia(path, width) {
  const key = `${path}|${width}`;
  let job = warmed.get(key);
  if (!job) {
    job = invoke("warm_media", { path, width })
      .then((ok) => {
        if (ok) ready.add(key);
        return ok;
      })
      .catch(() => false);
    warmed.set(key, job);
  }
  return job;
}

// URL inmediata para miniaturas ya preparadas: evita pintar el texto de
// respaldo durante un fotograma al abrir la ficha o cambiar de juego.
export function warmedMediaUrl(base, path, width) {
  if (!path) return null;
  return ready.has(`${path}|${width}`) ? mediaUrl(base, path, width) : null;
}

const boxes = new Map();
const BOX_STORE = "auera.media-boxes";
try {
  const saved = JSON.parse(localStorage.getItem(BOX_STORE) ?? "{}");
  for (const [key, value] of Object.entries(saved)) {
    if (value?.w && value?.h) boxes.set(key, value);
  }
} catch {}
let boxTimer = 0;
function saveBoxes() {
  clearTimeout(boxTimer);
  boxTimer = setTimeout(() => {
    try {
      localStorage.setItem(BOX_STORE, JSON.stringify(Object.fromEntries(boxes)));
    } catch {}
  }, 250);
}

export function mediaBox(path, width) {
  return boxes.get(`${path}|${width}`) ?? null;
}

export function fitBox(box, maxW, maxH) {
  if (!box?.w || !box?.h) return null;
  const scale = Math.min(maxW / box.w, maxH / box.h, 1);
  return { width: Math.round(box.w * scale), height: Math.round(box.h * scale) };
}

export function preloadImage(url, key = null) {
  return new Promise((resolve) => {
    const img = new Image();
    img.decoding = "async";
    img.onload = () => {
      const box = { w: img.naturalWidth, h: img.naturalHeight };
      if (key && box.w && box.h) {
        boxes.set(key, box);
        saveBoxes();
      }
      const done = () => resolve({ ok: true, ...box });
      if (typeof img.decode === "function") img.decode().then(done).catch(done);
      else done();
    };
    img.onerror = () => resolve({ ok: false, w: 0, h: 0 });
    img.src = url;
  });
}

export function rgbToHex(r, g, b) {
  return "#" + [r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("");
}

// Acento legible sobre el fondo: los tonos oscuros se suben de luz sin cambiar de tono.
export function glowRgb(hex) {
  const n = parseInt(hex.slice(1), 16);
  let r = (n >> 16) & 255;
  let g = (n >> 8) & 255;
  let b = n & 255;
  const luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  if (luma < 96) {
    const k = Math.min(3, 96 / Math.max(luma, 24));
    r = Math.round(Math.min(255, r * k + 30));
    g = Math.round(Math.min(255, g * k + 30));
    b = Math.round(Math.min(255, b * k + 30));
  }
  return { r, g, b };
}

export function glowOf(hex) {
  const { r, g, b } = glowRgb(hex);
  return `rgb(${r}, ${g}, ${b})`;
}

export function accentInk(rgb) {
  const luma = 0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b;
  if (luma < 120) return "#ffffff";
  if (luma >= 228) return "#000000";
  return "#ffffff";
}
