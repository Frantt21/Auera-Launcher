export function normalizeFps(value, fallback = 30) {
  const fps = Number(value);
  if (!Number.isFinite(fps)) return fallback;
  return Math.min(240, Math.max(0, Math.round(fps)));
}

export function fpsInterval(fps) {
  return fps > 0 ? 1000 / fps : 0;
}
