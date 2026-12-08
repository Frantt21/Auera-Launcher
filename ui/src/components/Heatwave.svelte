<script>
  import { onMount } from "svelte";
  import { fpsInterval, normalizeFps } from "../lib/fps";

  export let colors = ["#3b3f52", "#7b819a", "#b9bfd0", "#e8ebf3", "#ffffff"];
  export let paused = false;
  export let fps = 30;
  export let source = "bottom";
  export let speed = 1;
  export let opacity = 0.85;
  export let mouseInteraction = true;
  export let clickWave = true;

  const MAX_COLORS = 8;
  const MAX_WAVES = 3;
  const MAX_RENDER_DIM = 2400;
  const INTRO_SECONDS = 3.4;
  const WAVE_SECONDS = 2.8;

  const VERTEX = `#version 300 es
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

  const FRAGMENT = `#version 300 es
precision highp float;

uniform vec2 uRes;
uniform float uTime;
uniform vec3 uColors[${MAX_COLORS}];
uniform float uColorCount;
uniform vec4 uBackground;
uniform vec2 uOrigin;
uniform float uScale;
uniform float uAngle;
uniform float uSpacing;
uniform float uSpread;
uniform float uStretch;
uniform float uSharpness;
uniform float uHeat;
uniform float uFill;
uniform float uHaze;
uniform float uGrain;
uniform float uSeed;
uniform float uShimmer;
uniform float uFlow;
uniform vec4 uCursor;
uniform vec2 uDrag;
uniform vec2 uWaves[${MAX_WAVES}];
uniform vec2 uIntro;
uniform float uFade;
uniform float uOpacity;
out vec4 outColor;

uint hashu(uint x) {
  x ^= x >> 16u; x *= 0x7feb352du;
  x ^= x >> 15u; x *= 0x846ca68bu;
  x ^= x >> 16u; return x;
}
float hash12(vec2 p) {
  ivec2 c = ivec2(floor(p));
  uint h = hashu(uint(c.x) * 0x9e3779b9u ^ hashu(uint(c.y) + 0x7f4a7c15u));
  return float(h) / 4294967295.0;
}
float speckle(vec2 p) {
  ivec2 c = ivec2(floor(p));
  uint h = hashu(uint(c.x) * 0x9e3779b9u ^ hashu(uint(c.y) + 0x7f4a7c15u + uint(uSeed) * 0x632be5abu));
  return float(h) / 4294967295.0;
}

float noise(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  float a = hash12(i);
  float b = hash12(i + vec2(1.0, 0.0));
  float c = hash12(i + vec2(0.0, 1.0));
  float d = hash12(i + vec2(1.0, 1.0));
  return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

vec4 ramp(float v) {
  float x = clamp(v, 0.0, 1.0) * uColorCount;
  vec3 c = vec3(0.0);
  float keep = 1.0;
  for (int i = 0; i < ${MAX_COLORS}; i++) {
    if (float(i) >= uColorCount) break;
    float w = smoothstep(float(i), float(i) + 1.0, x);
    c = mix(c, uColors[i], w);
    keep *= 1.0 - w;
  }
  return vec4(c, 1.0 - keep);
}

float feather(float x, float w) {
  if (w <= 0.0) return 1.0;
  float t = clamp(min(x, 1.0 - x) / w, 0.0, 1.0);
  return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

void main() {
  vec2 R  = max(uRes, vec2(1.0));
  vec2 uv = gl_FragCoord.xy / R;
  float t = uTime;

  vec2 P = (uv - uOrigin) * vec2(R.x / R.y, 1.0) * uScale;
  vec2 toCursor = P - uCursor.xy;
  float spot = dot(toCursor, toCursor);
  float near = exp(-spot / 0.035);
  P -= toCursor * uCursor.w * near + uDrag * exp(-spot / 0.07);
  if (uShimmer > 0.0) {
    vec2 drift = vec2(0.0, -uFlow);
    float n1 = noise(P * vec2(6.0, 4.0) + drift) + 0.5 * noise(P * vec2(13.0, 9.0) + drift * 1.7 + 17.0);
    float n2 = noise(P * vec2(5.0, 7.0) + drift * 1.3 + 31.0);
    P += uShimmer * vec2(0.02 * (n1 - 0.75), 0.01 * (n2 - 0.5));
  }
  float ca = cos(uAngle);
  float sa = sin(uAngle);
  P = vec2(ca * P.x - sa * P.y, sa * P.x + ca * P.y);
  vec2 Q = P * vec2(uStretch, 1.0);
  float r  = length(Q);
  float th = atan(Q.x, Q.y);

  float rise = pow(max(r, 1e-4), 0.65) * 6.5;
  float u = rise / uSpacing - t * 0.15;
  float f = fract(u);

  float sp = f < 0.6 ? 0.5 * f / 0.6 : 0.5 + 0.5 * (f - 0.6) / 0.4;

  float ang  = exp(-pow(abs(th) / (0.68 * uSpread), 2.4));
  float wave = pow(sin(3.14159265 * sp), (1.6 + 2.6 * (1.0 - ang)) * uSharpness);

  float amp = 0.55 + 0.10 * smoothstep(0.14, 0.28, r)
                   + 0.10 * smoothstep(0.28, 0.43, r)
                   + 0.13 * smoothstep(0.43, 0.63, r)
                   + 0.12 * smoothstep(0.63, 0.85, r);
  float core = smoothstep(0.02, 0.12, r);
  amp *= core;

  float floorv = uFill * smoothstep(0.45, 0.85, r);
  float v = amp * ang * mix(wave, 1.0, floorv);
  v += uHaze * exp(-pow(th / uSpread, 2.0)) * smoothstep(0.03, 0.3, r);
  v *= uHeat;

  for (int k = 0; k < ${MAX_WAVES}; k++) {
    vec2 pulse = uWaves[k];
    if (pulse.y <= 0.0) continue;
    float band = rise - pulse.x;
    v += pulse.y * exp(-band * band / 0.2) * ang * core * mix(0.35, 1.0, wave);
  }
  v *= 1.0 + uCursor.z * near;
  v += uCursor.z * near * 0.05 * ang;
  v *= 1.0 - smoothstep(uIntro.x - 1.1, uIntro.x, rise);
  v += uIntro.y * exp(-pow((rise - uIntro.x + 0.45) / 0.4, 2.0)) * ang * core * mix(0.3, 1.0, wave) * 0.5;

  vec4 ink = ramp(v);
  ink *= feather(uv.x, uFade * 0.34) * feather(uv.y, uFade * 0.44);
  float speck = (speckle(gl_FragCoord.xy) - 0.5) * uGrain + (hash12(gl_FragCoord.xy) - 0.5) / 255.0;
  if (uBackground.a > 0.5) {
    vec3 col = ink.rgb + uBackground.rgb * (1.0 - ink.a) + speck;
    outColor = vec4(clamp(col, 0.0, 1.0), 1.0) * uOpacity;
    return;
  }
  vec3 col = ink.rgb + speck * ink.a;
  outColor = vec4(clamp(col, 0.0, ink.a), ink.a) * uOpacity;
}`;

  const SOURCES = ["bottom", "top", "left", "right", "center"];
  const clamp = (value, min, max) => Math.min(max, Math.max(min, value));

  function parseColor(value) {
    const text = String(value || "").trim();
    const hex = /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(text);
    if (hex) {
      const full = hex[1].length === 3 ? hex[1].replace(/./g, (digit) => digit + digit) : hex[1];
      return [0, 2, 4].map((index) => parseInt(full.slice(index, index + 2), 16) / 255);
    }
    const rgb = /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)/i.exec(text);
    if (rgb) return [rgb[1], rgb[2], rgb[3]].map((channel) => clamp(parseFloat(channel) / 255, 0, 1));
    return [1, 1, 1];
  }

  function placeSource(name, aspect) {
    if (name === "top") return { x: 0.5, y: 0.92, angle: Math.PI, scale: 1 };
    if (name === "left") return { x: 0.08, y: 0.5, angle: Math.PI / 2, scale: 1 / aspect };
    if (name === "right") return { x: 0.92, y: 0.5, angle: -Math.PI / 2, scale: 1 / aspect };
    if (name === "center") return { x: 0.5, y: 0.5, angle: 0, scale: 1.84 };
    return { x: 0.5, y: 0.08, angle: 0, scale: 1 };
  }

  function normalizeColors(list) {
    const palette = (Array.isArray(list) ? list : []).filter(Boolean).map(String).slice(0, MAX_COLORS);
    return palette.length ? palette : ["#3b3f52", "#7b819a", "#b9bfd0", "#e8ebf3", "#ffffff"];
  }

  function compile(gl, type, text) {
    const shader = gl.createShader(type);
    if (!shader) return null;
    gl.shaderSource(shader, text);
    gl.compileShader(shader);
    if (gl.getShaderParameter(shader, gl.COMPILE_STATUS)) return shader;
    gl.deleteShader(shader);
    return null;
  }

  function link(gl) {
    const vertex = compile(gl, gl.VERTEX_SHADER, VERTEX);
    const fragment = compile(gl, gl.FRAGMENT_SHADER, FRAGMENT);
    const program = gl.createProgram();
    if (!vertex || !fragment || !program) return null;
    gl.attachShader(program, vertex);
    gl.attachShader(program, fragment);
    gl.linkProgram(program);
    gl.deleteShader(vertex);
    gl.deleteShader(fragment);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      gl.deleteProgram(program);
      return null;
    }
    const uniforms = {};
    const count = gl.getProgramParameter(program, gl.ACTIVE_UNIFORMS);
    for (let index = 0; index < count; index++) {
      const info = gl.getActiveUniform(program, index);
      if (info) uniforms[info.name.replace(/\[0\]$/, "")] = gl.getUniformLocation(program, info.name);
    }
    return { program, uniforms };
  }

  // El shader se dibuja solo: las ondas nacen del borde inferior y el puntero las atrae.
  function createEngine(canvas, initial) {
    const container = canvas.parentElement;
    const gl = canvas.getContext("webgl2", {
      alpha: true,
      premultipliedAlpha: true,
      antialias: false,
      depth: false,
      stencil: false,
      powerPreference: "default",
    });
    const shader = gl ? link(gl) : null;
    if (!gl || !shader || !container) return null;

    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const settings = {
      colors: normalizeColors(initial.colors),
      source: SOURCES.includes(initial.source) ? initial.source : "bottom",
      speed: reduced ? initial.speed * 0.3 : initial.speed,
      opacity: clamp(initial.opacity, 0, 1),
      mouseInteraction: initial.mouseInteraction && !reduced,
      clickWave: initial.clickWave && !reduced,
      intro: !reduced,
    };

    const vao = gl.createVertexArray();
    const colorData = new Float32Array(MAX_COLORS * 3);
    const waveData = new Float32Array(MAX_WAVES * 2);
    const view = { width: 1, height: 1 };
    const state = {
      time: 0,
      flow: 0,
      frame: 0,
      surge: 0,
      clock: 0,
      intro: settings.intro ? 0 : INTRO_SECONDS + 1,
      pointer: { x: 0, y: 0, inside: false, placed: false },
      cursor: { x: 0.5, y: 0.5, glow: 0, energy: 0 },
      trail: { x: 0.5, y: 0.5 },
      drag: { x: 0, y: 0 },
      waves: [],
    };

    const updateColors = () => {
      colorData.fill(0);
      settings.colors.forEach((color, index) => colorData.set(parseColor(color), index * 3));
    };

    let raf = 0;
    let last = 0;
    let lastFrame = 0;
    let framerate = normalizeFps(fps);
    let paused = false;
    let visible = document.visibilityState !== "hidden";
    let lost = false;

    const render = () => {
      const aspect = view.width / view.height;
      const place = placeSource(settings.source, aspect);
      const u = shader.uniforms;
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.disable(gl.BLEND);
      gl.useProgram(shader.program);
      gl.bindVertexArray(vao);
      gl.uniform2f(u.uRes, canvas.width, canvas.height);
      gl.uniform1f(u.uTime, state.time);
      gl.uniform3fv(u.uColors, colorData);
      gl.uniform1f(u.uColorCount, settings.colors.length);
      gl.uniform4f(u.uBackground, 0, 0, 0, 0);
      gl.uniform2f(u.uOrigin, place.x, place.y);
      gl.uniform1f(u.uScale, place.scale);
      gl.uniform1f(u.uAngle, place.angle);
      gl.uniform1f(u.uSpacing, 1);
      gl.uniform1f(u.uSpread, 1);
      gl.uniform1f(u.uStretch, 0.68);
      gl.uniform1f(u.uSharpness, 1);
      gl.uniform1f(u.uHeat, 1);
      gl.uniform1f(u.uFill, 0.3);
      gl.uniform1f(u.uHaze, 0.025);
      gl.uniform1f(u.uGrain, 0.25);
      gl.uniform1f(u.uSeed, state.frame);
      gl.uniform1f(u.uShimmer, 0);
      gl.uniform1f(u.uFlow, state.flow);
      const { cursor } = state;
      gl.uniform4f(
        u.uCursor,
        (cursor.x - place.x) * aspect * place.scale,
        (cursor.y - place.y) * place.scale,
        cursor.glow * (0.28 + 0.5 * cursor.energy),
        cursor.glow * 0.1,
      );
      gl.uniform2f(u.uDrag, state.drag.x * aspect * place.scale, state.drag.y * place.scale);
      waveData.fill(0);
      state.waves.forEach((pulse, index) => {
        const age = state.clock - pulse.start;
        const life = clamp(1 - age / WAVE_SECONDS, 0, 1);
        waveData[index * 2] = -0.4 + age * 3.8;
        waveData[index * 2 + 1] = 0.7 * Math.pow(life, 1.6) * pulse.strength;
      });
      gl.uniform2fv(u.uWaves, waveData);
      const ramp = clamp(state.intro / INTRO_SECONDS, 0, 1);
      const eased = 1 - (1 - ramp) * (1 - ramp);
      gl.uniform2f(u.uIntro, ramp >= 1 ? 1000 : -0.6 + eased * 10.6, ramp >= 1 ? 0 : 1 - eased);
      gl.uniform1f(u.uFade, 0);
      gl.uniform1f(u.uOpacity, settings.opacity);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      gl.bindVertexArray(null);
    };

    const applyResize = () => {
      const width = Math.max(1, container.clientWidth);
      const height = Math.max(1, container.clientHeight);
      const base = Math.min(window.devicePixelRatio || 1, 2);
      const longest = Math.max(width, height) * base;
      const ratio = longest > MAX_RENDER_DIM ? (base * MAX_RENDER_DIM) / longest : base;
      canvas.width = Math.max(1, Math.round(width * ratio));
      canvas.height = Math.max(1, Math.round(height * ratio));
      view.width = width;
      view.height = height;
    };

    const frame = (now) => {
      raf = 0;
      if (paused || !visible || lost) return;
      const interval = fpsInterval(framerate);
      if (interval && now - lastFrame < interval - 1) {
        raf = requestAnimationFrame(frame);
        return;
      }
      const dt = last ? clamp((now - last) / 1000, 0.0005, 0.05) : 1 / 60;
      last = now;
      lastFrame = now;

      state.clock += dt;
      state.frame = (state.frame + 1) % 4096;
      state.intro = Math.min(INTRO_SECONDS, state.intro + dt);
      state.surge *= Math.exp(-dt / 0.6);
      state.time += dt * settings.speed * (1 + state.surge * 2.5);
      state.flow += dt * (0.7 + Math.abs(settings.speed) * 0.3);
      state.waves = state.waves.filter((pulse) => state.clock - pulse.start < WAVE_SECONDS);

      const { pointer, cursor, trail, drag } = state;
      const active = settings.mouseInteraction && pointer.inside;
      if (active) {
        const px = pointer.x / view.width;
        const py = 1 - pointer.y / view.height;
        const follow = 1 - Math.exp(-dt / 0.06);
        const stepX = (px - cursor.x) * follow;
        const stepY = (py - cursor.y) * follow;
        cursor.x += stepX;
        cursor.y += stepY;
        const aspect = view.width / view.height;
        const pace = Math.hypot(stepX * aspect, stepY) / dt;
        cursor.energy += (Math.min(1, pace * 0.8) - cursor.energy) * (1 - Math.exp(-dt / 0.25));
      } else {
        cursor.energy *= Math.exp(-dt / 0.4);
      }
      const lag = 1 - Math.exp(-dt / 0.22);
      trail.x += (cursor.x - trail.x) * lag;
      trail.y += (cursor.y - trail.y) * lag;
      const aspect = view.width / view.height;
      const pullX = (cursor.x - trail.x) * 0.7;
      const pullY = (cursor.y - trail.y) * 0.7;
      const pull = Math.hypot(pullX * aspect, pullY);
      const limit = 0.035 * cursor.glow;
      const scale = pull > limit ? limit / pull : 1;
      drag.x = pullX * scale;
      drag.y = pullY * scale;
      cursor.glow += ((active ? 1 : 0) - cursor.glow) * (1 - Math.exp(-dt / (active ? 0.3 : 0.55)));

      render();
      raf = requestAnimationFrame(frame);
    };

    const wake = () => {
      if (raf || paused || !visible || lost) return;
      last = 0;
      lastFrame = 0;
      raf = requestAnimationFrame(frame);
    };

    const locate = (event) => {
      const rect = container.getBoundingClientRect();
      const x = event.clientX - rect.left;
      const y = event.clientY - rect.top;
      return { x, y, inside: x >= 0 && y >= 0 && x <= rect.width && y <= rect.height };
    };

    const onPointerMove = (event) => {
      const spot = locate(event);
      const { pointer, cursor, trail } = state;
      if (spot.inside && !pointer.placed && cursor.glow < 0.05) {
        cursor.x = spot.x / Math.max(view.width, 1);
        cursor.y = 1 - spot.y / Math.max(view.height, 1);
        trail.x = cursor.x;
        trail.y = cursor.y;
      }
      pointer.x = spot.x;
      pointer.y = spot.y;
      pointer.inside = spot.inside;
      pointer.placed = spot.inside;
    };

    const onPointerDown = (event) => {
      if (!settings.mouseInteraction || !settings.clickWave || event.button !== 0) return;
      if (event.target instanceof Element && event.target.closest("a, button, input, textarea, select, label, [role=\"button\"]")) return;
      const spot = locate(event);
      if (!spot.inside) return;
      state.surge = Math.min(1.5, state.surge + 1);
      state.waves.push({ start: state.clock, strength: 1 });
      while (state.waves.length > MAX_WAVES) state.waves.shift();
    };

    const onPointerLeave = () => {
      state.pointer.inside = false;
      state.pointer.placed = false;
    };

    const onVisibility = () => {
      visible = document.visibilityState !== "hidden";
      wake();
    };

    const onLost = (event) => {
      event.preventDefault();
      lost = true;
      cancelAnimationFrame(raf);
      raf = 0;
    };

    const resize = () => {
      applyResize();
      if (!raf) render();
      wake();
    };

    const resizeObserver = new ResizeObserver(resize);
    resizeObserver.observe(container);
    window.addEventListener("pointermove", onPointerMove, { passive: true });
    window.addEventListener("pointerdown", onPointerDown);
    document.documentElement.addEventListener("pointerleave", onPointerLeave);
    document.addEventListener("visibilitychange", onVisibility);
    canvas.addEventListener("webglcontextlost", onLost);

    updateColors();
    resize();
    wake();

    return {
      setColors(next) {
        settings.colors = normalizeColors(next);
        updateColors();
      },
      setPaused(next) {
        paused = next;
        if (paused) {
          cancelAnimationFrame(raf);
          raf = 0;
        } else {
          wake();
        }
      },
      setFps(next) {
        framerate = normalizeFps(next);
        lastFrame = 0;
        wake();
      },
      destroy() {
        cancelAnimationFrame(raf);
        resizeObserver.disconnect();
        window.removeEventListener("pointermove", onPointerMove);
        window.removeEventListener("pointerdown", onPointerDown);
        document.documentElement.removeEventListener("pointerleave", onPointerLeave);
        document.removeEventListener("visibilitychange", onVisibility);
        canvas.removeEventListener("webglcontextlost", onLost);
        if (!gl.isContextLost()) {
          gl.deleteVertexArray(vao);
          gl.deleteProgram(shader.program);
        }
      },
    };
  }

  let canvas;
  let engine = null;

  $: if (engine) engine.setColors(colors);
  $: if (engine) engine.setPaused(paused);
  $: if (engine) engine.setFps(fps);

  onMount(() => {
    engine = createEngine(canvas, { colors, source, speed, opacity, mouseInteraction, clickWave });
    return () => {
      engine?.destroy();
      engine = null;
    };
  });
</script>

<div class="heatwave" aria-hidden="true">
  <canvas bind:this={canvas}></canvas>
</div>

<style>
  .heatwave {
    position: absolute;
    inset: 0;
    z-index: 0;
    overflow: hidden;
    pointer-events: none;
  }

  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }
</style>
