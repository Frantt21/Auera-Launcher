<script>
  import { onMount } from "svelte";
  import { fpsInterval, normalizeFps } from "../lib/fps";

  export let imageSrc = "";
  export let paused = false;
  export let fps = 30;
  export let view = { x: 0, y: 0, zoom: 1 };

  const VERTEX = `#version 300 es
in vec2 aPosition;
out vec2 vUv;
void main() {
  vUv = aPosition * 0.5 + 0.5;
  gl_Position = vec4(aPosition, 0.0, 1.0);
}`;

  const FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D uImage;
uniform sampler2D uField;
uniform vec2 uGrid;
uniform vec2 uCover;
uniform vec2 uOffset;
uniform float uSoftness;
uniform float uChroma;
uniform float uReveal;
in vec2 vUv;
out vec4 outColor;

vec2 fieldAt(ivec2 cell) {
  return texelFetch(uField, clamp(cell, ivec2(0), ivec2(uGrid) - 1), 0).rg;
}

vec3 sampleImage(vec2 uv) {
  return texture(uImage, (uv - 0.5) * uCover + 0.5 - uOffset).rgb;
}

void main() {
  vec2 uv = vec2(vUv.x, 1.0 - vUv.y);
  vec2 g = uv * uGrid;
  vec2 blocky = fieldAt(ivec2(floor(g)));
  vec2 p = g - 0.5;
  ivec2 base = ivec2(floor(p));
  vec2 f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  vec2 soft = mix(
    mix(fieldAt(base), fieldAt(base + ivec2(1, 0)), f.x),
    mix(fieldAt(base + ivec2(0, 1)), fieldAt(base + ivec2(1, 1)), f.x),
    f.y
  );
  vec2 shift = mix(blocky, soft, uSoftness);
  float spread = uChroma * 0.35;
  vec3 color = vec3(
    sampleImage(uv - shift * (1.0 + spread)).r,
    sampleImage(uv - shift).g,
    sampleImage(uv - shift * (1.0 - spread)).b
  );
  outColor = vec4(color * uReveal, uReveal);
}`;

  const GAIN = 18;
  const RIPPLE_LIFE = 1.6;

  const clamp = (value, min, max) => Math.min(max, Math.max(min, value));

  function hash(x, y, z) {
    let h = Math.imul(x, 0x27d4eb2d) ^ Math.imul(y, 0x165667b1) ^ Math.imul(z, 0x2c1b3c6d);
    h = Math.imul(h ^ (h >>> 15), 0x85ebca6b);
    h = Math.imul(h ^ (h >>> 13), 0xc2b2ae35);
    return ((h ^ (h >>> 16)) >>> 0) / 2147483648 - 1;
  }

  function compile(gl, type, source) {
    const shader = gl.createShader(type);
    if (!shader) return null;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (gl.getShaderParameter(shader, gl.COMPILE_STATUS)) return shader;
    gl.deleteShader(shader);
    return null;
  }

  function createEngine(canvas, initialSrc) {
    const root = canvas.parentElement;
    const gl = canvas.getContext("webgl2", {
      alpha: true,
      premultipliedAlpha: true,
      antialias: false,
      depth: false,
      stencil: false,
    });
    if (!root || !canvas || !gl) return null;

    const vertex = compile(gl, gl.VERTEX_SHADER, VERTEX);
    const fragment = compile(gl, gl.FRAGMENT_SHADER, FRAGMENT);
    const program = gl.createProgram();
    if (!vertex || !fragment || !program) return null;
    gl.attachShader(program, vertex);
    gl.attachShader(program, fragment);
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      gl.deleteProgram(program);
      gl.deleteShader(vertex);
      gl.deleteShader(fragment);
      return null;
    }
    gl.useProgram(program);

    const buffer = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const position = gl.getAttribLocation(program, "aPosition");
    gl.enableVertexAttribArray(position);
    gl.vertexAttribPointer(position, 2, gl.FLOAT, false, 0, 0);

    const uniforms = {};
    for (const name of ["uImage", "uField", "uGrid", "uCover", "uOffset", "uSoftness", "uChroma", "uReveal"]) {
      uniforms[name] = gl.getUniformLocation(program, name);
    }
    gl.uniform1i(uniforms.uImage, 0);
    gl.uniform1i(uniforms.uField, 1);

    const imageTexture = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, imageTexture);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([0, 0, 0, 0]));
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.MIRRORED_REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.MIRRORED_REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);

    const fieldTexture = gl.createTexture();
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, fieldTexture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);

    const settings = {
      grid: 15,
      radius: 0.18,
      strength: 0.15,
      relaxation: 0.96,
      mode: "drag",
      softness: 0,
      chroma: 0,
      idle: 0.3,
      clickRipple: true,
      intro: true,
    };

    const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
    const pointer = { x: 0, y: 0, px: 0, py: 0, inside: false };
    const state = {
      width: 1,
      height: 1,
      cols: 0,
      rows: 0,
      sim: new Float32Array(0),
      out: new Float32Array(0),
      ripples: [],
      time: 0,
      reveal: 0,
      loaded: false,
      imageAspect: 1,
      view: { x: 0, y: 0, zoom: 1 },
      request: 0,
      lastMove: -10,
      phantom: 1,
    };
    let raf = 0;
    let last = 0;
    let lastFrame = 0;
    let framerate = normalizeFps(fps);
    let visible = true;
    let alive = true;
    let paused = false;
    let currentSrc = null;

    const layout = () => {
      const cols = settings.grid;
      const rows = Math.max(1, Math.round((cols * state.height) / state.width));
      if (cols === state.cols && rows === state.rows) return;
      state.cols = cols;
      state.rows = rows;
      state.sim = new Float32Array(cols * rows * 2);
      state.out = new Float32Array(cols * rows * 2);
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, fieldTexture);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RG32F, cols, rows, 0, gl.RG, gl.FLOAT, state.out);
    };

    const scramble = () => {
      const { sim, cols, rows, width, height } = state;
      const reach = Math.min(width, height) * 0.12;
      for (let row = 0; row < rows; row++) {
        for (let col = 0; col < cols; col++) {
          const index = (row * cols + col) * 2;
          sim[index] = (hash(col + 1, row + 1, 11) * reach) / width;
          sim[index + 1] = (hash(col + 1, row + 1, 23) * reach) / height;
        }
      }
    };

    const brush = (x, y, dx, dy, weight) => {
      const { sim, cols, rows, width, height } = state;
      const reach = Math.max(1, settings.radius * width);
      const cellWidth = width / cols;
      const cellHeight = height / rows;
      const speed = Math.hypot(dx, dy);
      const limit = (0.25 + settings.strength) * 0.4 * width;
      const fromCol = Math.max(0, Math.floor((x - reach) / cellWidth));
      const toCol = Math.min(cols - 1, Math.floor((x + reach) / cellWidth));
      const fromRow = Math.max(0, Math.floor((y - reach) / cellHeight));
      const toRow = Math.min(rows - 1, Math.floor((y + reach) / cellHeight));
      for (let row = fromRow; row <= toRow; row++) {
        for (let col = fromCol; col <= toCol; col++) {
          const ox = (col + 0.5) * cellWidth - x;
          const oy = (row + 0.5) * cellHeight - y;
          const distance = Math.hypot(ox, oy);
          if (distance >= reach) continue;
          const t = 1 - (distance / reach) ** 2;
          const k = settings.strength * GAIN * weight * t * t;
          let vx = dx;
          let vy = dy;
          if (settings.mode !== "drag") {
            const nx = distance > 0 ? ox / distance : 0;
            const ny = distance > 0 ? oy / distance : 0;
            vx = settings.mode === "push" ? nx * speed : -ny * speed;
            vy = settings.mode === "push" ? ny * speed : nx * speed;
          }
          const index = (row * cols + col) * 2;
          const px = sim[index] * width + vx * k;
          const py = sim[index + 1] * height + vy * k;
          const length = Math.hypot(px, py);
          const scale = length > 0 ? (limit * Math.tanh(length / limit)) / length : 0;
          sim[index] = (px * scale) / width;
          sim[index + 1] = (py * scale) / height;
        }
      }
    };

    const wander = (t) => [
      state.width * (0.5 + 0.34 * Math.sin(t * 0.43) + 0.08 * Math.sin(t * 1.21 + 1.7)),
      state.height * (0.5 + 0.3 * Math.sin(t * 0.61 + 0.9) + 0.08 * Math.cos(t * 1.03 + 0.4)),
    ];

    const simulate = (dt) => {
      const { sim } = state;
      const decay = Math.pow(settings.relaxation, dt * 60);
      let peak = 0;
      for (let index = 0; index < sim.length; index++) {
        sim[index] *= decay;
        if (Math.abs(sim[index]) < 1e-5) sim[index] = 0;
        else peak = Math.max(peak, Math.abs(sim[index]));
      }
      if (settings.strength <= 0) return peak;

      const dx = pointer.x - pointer.px;
      const dy = pointer.y - pointer.py;
      pointer.px = pointer.x;
      pointer.py = pointer.y;
      if (pointer.inside && (dx || dy)) {
        state.lastMove = state.time;
        brush(pointer.x, pointer.y, dx, dy, 1);
        peak = Math.max(peak, 1e-3);
      }

      const drift = reduce ? 0 : settings.idle;
      const resting = state.time - state.lastMove > 2.5;
      state.phantom = clamp(state.phantom + (resting ? dt : -dt * 3), 0, 1);
      if (drift > 0 && state.phantom > 0) {
        const [x, y] = wander(state.time);
        const [px, py] = wander(state.time - dt);
        brush(x, y, x - px, y - py, drift * 0.6 * state.phantom * state.phantom);
      }
      return peak;
    };

    const compose = () => {
      const { sim, out, cols, rows, width, height, time } = state;
      out.set(sim);
      if (state.ripples.length) {
        const cellWidth = width / cols;
        const cellHeight = height / rows;
        const span = Math.hypot(width, height);
        const band = Math.max(cellWidth, cellHeight) * 1.2 + span * 0.03;
        const amount = width * (0.03 + settings.strength * 0.3);
        state.ripples = state.ripples.filter((ripple) => time - ripple.start < RIPPLE_LIFE);
        for (const ripple of state.ripples) {
          const age = (time - ripple.start) / RIPPLE_LIFE;
          const front = age * span * 0.75;
          const fade = (1 - age) ** 2;
          for (let row = 0; row < rows; row++) {
            for (let col = 0; col < cols; col++) {
              const ox = (col + 0.5) * cellWidth - ripple.x;
              const oy = (row + 0.5) * cellHeight - ripple.y;
              const distance = Math.hypot(ox, oy);
              const wave = Math.exp(-(((distance - front) / band) ** 2)) * fade;
              if (wave < 0.002 || distance === 0) continue;
              const index = (row * cols + col) * 2;
              out[index] += (ox / distance) * ((wave * amount) / width);
              out[index + 1] += (oy / distance) * ((wave * amount) / height);
            }
          }
        }
      }
    };

    const render = () => {
      const { width, height, imageAspect } = state;
      const aspect = width / height;
      const cover = aspect > imageAspect ? [1, imageAspect / aspect] : [aspect / imageAspect, 1];
      const zoom = clamp(Number(state.view.zoom) || 1, 1, 4);
      const coverWidth = aspect > imageAspect ? width : height * imageAspect;
      const coverHeight = aspect > imageAspect ? width / imageAspect : height;
      const maxX = Math.max(0, (coverWidth * zoom - width) / 2);
      const maxY = Math.max(0, (coverHeight * zoom - height) / 2);
      const tx = clamp(Number(state.view.x) || 0, -1, 1) * maxX;
      const ty = clamp(Number(state.view.y) || 0, -1, 1) * maxY;
      const offsetX = tx / Math.max(1, coverWidth * zoom);
      const offsetY = ty / Math.max(1, coverHeight * zoom);
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, imageTexture);
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, fieldTexture);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, state.cols, state.rows, gl.RG, gl.FLOAT, state.out);
      gl.uniform2f(uniforms.uGrid, state.cols, state.rows);
      gl.uniform2f(uniforms.uCover, cover[0] / zoom, cover[1] / zoom);
      gl.uniform2f(uniforms.uOffset, offsetX, offsetY);
      gl.uniform1f(uniforms.uSoftness, settings.softness);
      gl.uniform1f(uniforms.uChroma, settings.chroma);
      gl.uniform1f(uniforms.uReveal, state.reveal);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    };

    const frame = (now) => {
      raf = 0;
      if (paused || !alive || !visible || document.hidden) return;
      const interval = fpsInterval(framerate);
      if (interval && now - lastFrame < interval - 1) {
        raf = requestAnimationFrame(frame);
        return;
      }
      const dt = last ? Math.min(0.05, (now - last) / 1000) : 1 / 60;
      last = now;
      lastFrame = now;
      state.time += dt;
      layout();
      if (state.loaded) state.reveal = reduce ? 1 : Math.min(1, state.reveal + dt / 0.6);
      const peak = simulate(dt);
      compose();
      render();
      const busy = state.loaded && (peak > 0 || state.ripples.length > 0 || (settings.idle > 0 && !reduce) || state.reveal < 1);
      if (busy) raf = requestAnimationFrame(frame);
      else last = 0;
    };

    const wake = () => {
      if (raf || paused || !alive || !visible) return;
      last = 0;
      lastFrame = 0;
      raf = requestAnimationFrame(frame);
    };

    const load = (src) => {
      if (!src || src === currentSrc) return;
      currentSrc = src;
      const request = ++state.request;
      const image = new Image();
      image.crossOrigin = "anonymous";
      image.decoding = "async";
      image.onload = () => {
        if (!alive || request !== state.request) return;
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, imageTexture);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
        gl.generateMipmap(gl.TEXTURE_2D);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
        state.imageAspect = image.naturalWidth / Math.max(1, image.naturalHeight);
        state.reveal = 0;
        layout();
        if (settings.intro && !reduce) scramble();
        state.loaded = true;
        wake();
      };
      image.src = src;
    };

    const onPointerMove = (event) => {
      const rect = root.getBoundingClientRect();
      const x = event.clientX - rect.left;
      const y = event.clientY - rect.top;
      const inside = x >= 0 && y >= 0 && x <= rect.width && y <= rect.height;
      if (inside && !pointer.inside) {
        pointer.px = x;
        pointer.py = y;
      }
      pointer.x = x;
      pointer.y = y;
      pointer.inside = inside;
      if (inside) wake();
    };

    const onVisibility = () => {
      if (!document.hidden) wake();
    };

    const onPointerDown = (event) => {
      if (!settings.clickRipple || reduce) return;
      const rect = root.getBoundingClientRect();
      const x = event.clientX - rect.left;
      const y = event.clientY - rect.top;
      if (x < 0 || y < 0 || x > rect.width || y > rect.height) return;
      state.ripples.push({ x, y, start: state.time });
      if (state.ripples.length > 4) state.ripples.shift();
      wake();
    };

    const resize = () => {
      const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
      state.width = Math.max(1, root.clientWidth);
      state.height = Math.max(1, root.clientHeight);
      canvas.width = Math.round(state.width * dpr);
      canvas.height = Math.round(state.height * dpr);
      layout();
      compose();
      render();
      wake();
    };

    const resizeObserver = new ResizeObserver(resize);
    resizeObserver.observe(root);
    const visibility = new IntersectionObserver((entries) => {
      visible = entries.some((entry) => entry.isIntersecting);
      if (visible) {
        last = 0;
        wake();
      }
    });
    visibility.observe(root);
    window.addEventListener("pointermove", onPointerMove, { passive: true });
    window.addEventListener("pointerdown", onPointerDown, { passive: true });
    document.addEventListener("visibilitychange", onVisibility);

    resize();
    load(initialSrc);

    return {
      load,
      setView(next) {
        state.view = next ?? { x: 0, y: 0, zoom: 1 };
        compose();
        render();
        wake();
      },
      setFps(next) {
        framerate = normalizeFps(next);
        lastFrame = 0;
        wake();
      },
      setPaused(next) {
        paused = next;
        if (paused) {
          cancelAnimationFrame(raf);
          raf = 0;
        } else {
          last = 0;
          lastFrame = 0;
          wake();
        }
      },
      destroy() {
        alive = false;
        cancelAnimationFrame(raf);
        resizeObserver.disconnect();
        visibility.disconnect();
        window.removeEventListener("pointermove", onPointerMove);
        window.removeEventListener("pointerdown", onPointerDown);
        document.removeEventListener("visibilitychange", onVisibility);
        gl.deleteTexture(imageTexture);
        gl.deleteTexture(fieldTexture);
        gl.deleteBuffer(buffer);
        gl.deleteProgram(program);
        gl.deleteShader(vertex);
        gl.deleteShader(fragment);
      },
    };
  }

  let canvas;
  let engine = null;

  $: if (engine) engine.load(imageSrc);
  $: if (engine) engine.setView(view);
  $: if (engine) engine.setPaused(paused);
  $: if (engine) engine.setFps(fps);

  onMount(() => {
    engine = createEngine(canvas, imageSrc);
    return () => {
      engine?.destroy();
      engine = null;
    };
  });
</script>

<div class="grid-distortion" aria-hidden="true">
  <canvas bind:this={canvas}></canvas>
</div>

<style>
  .grid-distortion {
    position: absolute;
    inset: 0;
    z-index: 2;
    overflow: hidden;
    pointer-events: none;
  }

  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }
</style>
