<script>
  import { onDestroy, onMount } from "svelte";
  import { t } from "../lib/i18n";

  export let src = "";
  export let label = "3D";
  export let spin = false;

  const W = 205;
  const H = 300;
  const TEX = 64;
  const CAMERA = 60;

  let canvas;
  let ctx;
  let imageData;
  let pixels;
  let depth;
  let texture = null;
  let textureHeight = 64;
  let textureSrc = null;
  let loadToken = 0;
  let loading = false;
  let failed = false;
  let mounted = false;

  let yaw = 0;
  const pitch = 0.1;

  let reduced = false;
  let spinning = false;
  let raf = 0;
  let lastTs = 0;

  $: if (src !== textureSrc) {
    textureSrc = src;
    loadTexture(src);
  }

  $: if (mounted && spin !== spinning) {
    spinning = spin;
    if (!spinning) {
      if (raf) cancelAnimationFrame(raf);
      raf = 0;
      yaw = 0;
      draw();
    } else {
      ensureSpin();
    }
  }

  onMount(() => {
    mounted = true;
    ctx = canvas.getContext("2d");
    imageData = ctx.createImageData(W, H);
    pixels = imageData.data;
    depth = new Float32Array(W * H);
    reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches ?? false;
    spinning = spin;
    if (texture) draw();
    ensureSpin();
  });

  onDestroy(() => {
    mounted = false;
    loadToken += 1;
    texture = null;
    if (raf) cancelAnimationFrame(raf);
    raf = 0;
  });

  async function loadTexture(url) {
    const token = ++loadToken;
    texture = null;
    failed = false;
    loading = Boolean(url);
    if (ctx) draw();
    if (!url) {
      loading = false;
      return;
    }
    try {
      const response = await fetch(url);
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      const blob = await response.blob();
      const bitmap = await createImageBitmap(blob);
      if (token !== loadToken) {
        bitmap.close();
        return;
      }
      const off = document.createElement("canvas");
      off.width = TEX;
      off.height = TEX;
      const octx = off.getContext("2d", { willReadFrequently: true });
      octx.imageSmoothingEnabled = false;
      octx.clearRect(0, 0, TEX, TEX);
      octx.drawImage(bitmap, 0, 0);
      textureHeight = bitmap.height;
      bitmap.close();
      texture = new Uint8ClampedArray(octx.getImageData(0, 0, TEX, TEX).data);
      if (token === loadToken) {
        loading = false;
        draw();
        ensureSpin();
      }
    } catch {
      if (token === loadToken) {
        loading = false;
        failed = true;
      }
    }
  }

  function ensureSpin() {
    if (!mounted || !spinning || reduced || !texture || raf) return;
    lastTs = 0;
    raf = requestAnimationFrame(tick);
  }

  function tick(ts) {
    raf = 0;
    if (!mounted || !spinning || reduced || !texture) return;
    if (!lastTs) lastTs = ts;
    const elapsed = ts - lastTs;
    if (elapsed >= 33) {
      lastTs = ts;
      yaw = (yaw + Math.min(0.1, elapsed / 1000) * 0.5) % (Math.PI * 2);
      draw();
    }
    raf = requestAnimationFrame(tick);
  }

  function modelParts() {
    const legacy = textureHeight <= 32;
    const armW = 4;
    const armX = 4 + armW / 2;
    const parts = [
      { uv: [0, 0], pos: [0, 28, 0], size: [8, 8, 8], grow: 0 },
      { uv: [16, 16], pos: [0, 18, 0], size: [8, 12, 4], grow: 0 },
      { uv: [40, 16], pos: [-armX, 18, 0], size: [armW, 12, 4], grow: 0 },
      { uv: legacy ? [40, 16] : [32, 48], pos: [armX, 18, 0], size: [armW, 12, 4], grow: 0 },
      { uv: [0, 16], pos: [-2, 6, 0], size: [4, 12, 4], grow: 0 },
      { uv: legacy ? [0, 16] : [16, 48], pos: [2, 6, 0], size: [4, 12, 4], grow: 0 },
    ];
    if (!legacy) {
      parts.push(
        { uv: [32, 0], pos: [0, 28, 0], size: [8, 8, 8], grow: 0.5 },
        { uv: [16, 32], pos: [0, 18, 0], size: [8, 12, 4], grow: 0.25 },
        { uv: [40, 32], pos: [-armX, 18, 0], size: [armW, 12, 4], grow: 0.25 },
        { uv: [48, 48], pos: [armX, 18, 0], size: [armW, 12, 4], grow: 0.25 },
        { uv: [0, 32], pos: [-2, 6, 0], size: [4, 12, 4], grow: 0.25 },
        { uv: [0, 48], pos: [2, 6, 0], size: [4, 12, 4], grow: 0.25 },
      );
    }
    return parts;
  }

  function draw() {
    if (!ctx || !pixels) return;
    pixels.fill(0);
    depth.fill(-Infinity);
    if (texture) {
      const cosY = Math.cos(yaw);
      const sinY = Math.sin(yaw);
      const cosX = Math.cos(pitch);
      const sinX = Math.sin(pitch);
      const scale = 7.4;
      const cx = W / 2;
      const cy = H / 2 + 8;

      const project = ([x, y, z]) => {
        const py = y - 16;
        const y1 = py * cosX - z * sinX;
        const z1 = py * sinX + z * cosX;
        const x2 = x * cosY + z1 * sinY;
        const z2 = -x * sinY + z1 * cosY;
        const factor = CAMERA / Math.max(CAMERA - z2, 12);
        return {
          x: cx + x2 * scale * factor,
          y: cy - y1 * scale * factor,
          z: z2,
        };
      };

      for (const part of modelParts()) {
        drawBox(part, project);
      }
    }
    ctx.putImageData(imageData, 0, 0);
  }

  function drawBox(part, project) {
    const [u, v] = part.uv;
    const [sw, sh, sd] = part.size;
    const [cx, cy, cz] = part.pos;
    const hx = sw / 2 + part.grow;
    const hy = sh / 2 + part.grow;
    const hz = sd / 2 + part.grow;
    const x0 = cx - hx;
    const x1 = cx + hx;
    const y0 = cy - hy;
    const y1 = cy + hy;
    const z0 = cz - hz;
    const z1 = cz + hz;

    const frontU = u + sd;
    const frontV = v + sd;
    const sideV = v + sd;
    const leftU = u + sd + sw;
    const backU = u + sd + sw + sd;
    const topV = v;
    const bottomU = u + sd + sw;

    const quads = [
      {
        pts: [
          [x0, y1, z1],
          [x1, y1, z1],
          [x1, y0, z1],
          [x0, y0, z1],
        ],
        uv: [
          [frontU, frontV],
          [frontU + sw, frontV],
          [frontU + sw, frontV + sh],
          [frontU, frontV + sh],
        ],
      },
      {
        pts: [
          [x1, y1, z0],
          [x0, y1, z0],
          [x0, y0, z0],
          [x1, y0, z0],
        ],
        uv: [
          [backU, sideV],
          [backU + sw, sideV],
          [backU + sw, sideV + sh],
          [backU, sideV + sh],
        ],
      },
      {
        pts: [
          [x0, y1, z0],
          [x0, y1, z1],
          [x0, y0, z1],
          [x0, y0, z0],
        ],
        uv: [
          [u, sideV],
          [u + sd, sideV],
          [u + sd, sideV + sh],
          [u, sideV + sh],
        ],
      },
      {
        pts: [
          [x1, y1, z1],
          [x1, y1, z0],
          [x1, y0, z0],
          [x1, y0, z1],
        ],
        uv: [
          [leftU, sideV],
          [leftU + sd, sideV],
          [leftU + sd, sideV + sh],
          [leftU, sideV + sh],
        ],
      },
      {
        pts: [
          [x0, y1, z0],
          [x1, y1, z0],
          [x1, y1, z1],
          [x0, y1, z1],
        ],
        uv: [
          [frontU, topV],
          [frontU + sw, topV],
          [frontU + sw, topV + sd],
          [frontU, topV + sd],
        ],
      },
      {
        pts: [
          [x1, y0, z1],
          [x0, y0, z1],
          [x0, y0, z0],
          [x1, y0, z0],
        ],
        uv: [
          [bottomU, topV],
          [bottomU + sw, topV],
          [bottomU + sw, topV + sd],
          [bottomU, topV + sd],
        ],
      },
    ];

    for (const quad of quads) {
      const p = quad.pts.map(project);
      const verts = p.map((point, index) => ({
        x: point.x,
        y: point.y,
        z: point.z,
        u: quad.uv[index][0],
        v: quad.uv[index][1],
      }));
      rasterTriangle(verts[0], verts[1], verts[2]);
      rasterTriangle(verts[0], verts[2], verts[3]);
    }
  }

  function rasterTriangle(a, b, c) {
    const minX = Math.max(0, Math.floor(Math.min(a.x, b.x, c.x)));
    const maxX = Math.min(W - 1, Math.ceil(Math.max(a.x, b.x, c.x)));
    const minY = Math.max(0, Math.floor(Math.min(a.y, b.y, c.y)));
    const maxY = Math.min(H - 1, Math.ceil(Math.max(a.y, b.y, c.y)));
    if (minX > maxX || minY > maxY) return;

    const denom = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
    if (Math.abs(denom) < 1e-6) return;
    const inv = 1 / denom;

    for (let py = minY; py <= maxY; py += 1) {
      const y = py + 0.5;
      for (let px = minX; px <= maxX; px += 1) {
        const x = px + 0.5;
        const l0 = ((b.y - c.y) * (x - c.x) + (c.x - b.x) * (y - c.y)) * inv;
        const l1 = ((c.y - a.y) * (x - c.x) + (a.x - c.x) * (y - c.y)) * inv;
        const l2 = 1 - l0 - l1;
        if (l0 < -0.0001 || l1 < -0.0001 || l2 < -0.0001) continue;

        const z = l0 * a.z + l1 * b.z + l2 * c.z;
        const index = py * W + px;
        if (z <= depth[index]) continue;

        const u = Math.floor(l0 * a.u + l1 * b.u + l2 * c.u);
        const v = Math.floor(l0 * a.v + l1 * b.v + l2 * c.v);
        if (u < 0 || u >= TEX || v < 0 || v >= TEX) continue;
        const texel = (v * TEX + u) * 4;
        const alpha = texture[texel + 3];
        if (alpha < 8) continue;

        const dst = index * 4;
        const opacity = alpha / 255;
        const invAlpha = 1 - opacity;
        pixels[dst] = texture[texel] * opacity + pixels[dst] * invAlpha;
        pixels[dst + 1] = texture[texel + 1] * opacity + pixels[dst + 1] * invAlpha;
        pixels[dst + 2] = texture[texel + 2] * opacity + pixels[dst + 2] * invAlpha;
        pixels[dst + 3] = Math.min(255, alpha + pixels[dst + 3] * invAlpha);
        depth[index] = z;
      }
    }
  }
</script>

<div class="skin-preview" class:failed role="img" aria-label={label}>
  <canvas bind:this={canvas} width={W} height={H} aria-hidden="true"></canvas>
  {#if loading}
    <span class="skin-preview-state">{$t("minecraft.skinPreviewLoading")}</span>
  {:else if failed}
    <span class="skin-preview-state">{$t("minecraft.skinPreviewError")}</span>
  {/if}
</div>

<style>
  .skin-preview {
    position: relative;
    width: 100%;
    max-width: 224px;
    aspect-ratio: 205 / 300;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .skin-preview::before {
    content: "";
    position: absolute;
    left: 50%;
    bottom: 5%;
    width: 58%;
    height: 11%;
    border-radius: 50%;
    background: radial-gradient(closest-side, rgba(0, 0, 0, 0.5), transparent 78%);
    transform: translateX(-50%);
    pointer-events: none;
  }

  canvas {
    position: relative;
    z-index: 1;
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
    outline: none;
    pointer-events: none;
  }

  .skin-preview-state {
    position: absolute;
    z-index: 2;
    padding: 4px 8px;
    border-radius: 999px;
    background: rgba(0, 0, 0, 0.45);
    color: var(--muted);
    font-size: 11px;
    pointer-events: none;
    text-align: center;
  }
</style>
