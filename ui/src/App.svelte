<script>
  import { onMount, tick } from "svelte";
  import { fly, fade } from "svelte/transition";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { getCurrent as getCurrentDeepLink, onOpenUrl } from "@tauri-apps/plugin-deep-link";
  import Titlebar from "./components/Titlebar.svelte";
  import Rail from "./components/Rail.svelte";
  import Library from "./components/Library.svelte";
  import ConsoleInfo from "./components/ConsoleInfo.svelte";
  import GameOptions from "./components/GameOptions.svelte";
  import Detail from "./components/Detail.svelte";
  import Settings from "./components/Settings.svelte";
  import IgnoredScanDialog from "./components/IgnoredScanDialog.svelte";
  import Profile from "./components/Profile.svelte";
  import Toasts from "./components/Toasts.svelte";
  import GamepadHints from "./components/GamepadHints.svelte";
  import VirtualKeyboard from "./components/VirtualKeyboard.svelte";
  import LightRays from "./components/LightRays.svelte";
  import Aurora from "./components/Aurora.svelte";
  import GridDistortion from "./components/GridDistortion.svelte";
  import GhostFibers from "./components/GhostFibers.svelte";
  import Heatwave from "./components/Heatwave.svelte";
  import Prism from "./components/Prism.svelte";
  import FaultyTerminal from "./components/FaultyTerminal.svelte";
  import Grainient from "./components/Grainient.svelte";
  import Icon from "./components/Icon.svelte";
  import appIcon from "./assets/app-icon.png";
  import { mediaUrl, rgbToHex, warmMedia, preloadImage, mediaBox } from "./lib/tauri";
  import { navLog, navLogNow } from "./lib/navlog";
  import { moveRelative, orderByIds } from "./lib/order";
  import { playSound, setSoundEnabled } from "./lib/sound";
  import { locale, t } from "./lib/i18n";
  import { clearFocus, currentFocus, ensureFocus, focusables, focusElement, focusInitial, isVisible, navigate } from "./lib/gamepad";
  import { modalBackdrop, modalPanelIn, modalPanelOut } from "./lib/transitions";

  const DEFAULT_ACCENT = "#e6e6ec";
  const NEUTRAL_STOPS = ["#f7f7ff", "#c3c7d6", "#f7f7ff"];
  // Espera algo más que el repeat del D-pad (180 ms) para no actualizar
  // fondo ni resumen entre pasos mientras se mantiene pulsado.
  const CONSOLE_SETTLE_DELAY = 220;
  const HOME_DOUBLE_MS = 520;
  const LOGO_WIDTH = 512;
  const appWindow = getCurrentWindow();

  function mixHex(a, b, amount) {
    const from = hexChannels(a);
    const to = hexChannels(b);
    return `#${from
      .map((value, index) => Math.round(value + (to[index] - value) * amount).toString(16).padStart(2, "0"))
      .join("")}`;
  }

  function hexChannels(value) {
    const hex = /^#[0-9a-f]{6}$/i.test(value) ? value.slice(1) : "e6e6ec";
    return [0, 2, 4].map((index) => parseInt(hex.slice(index, index + 2), 16));
  }

  function accentStops(accent) {
    return [mixHex(accent, "#ffffff", 0.5), accent, mixHex(accent, "#ffffff", 0.72)];
  }

  let cfg = null;
  let prefs = { sort: "recent", source: null, platform: null, favorites_only: false, library_order: [], rail_order: [] };
  let games = [];
  let protons = [];
  let mediaBase = "";
  let dataDir = "";
  let os = "";
  let hyprland = false;
  let busy = { scanning: false, art: false, tiers: false, prefix: false };
  let running = null;
  let minecraft = null;
  let log = [];
  let toasts = [];
  let cloud = null;

  let view = "library";
  let selectedId = null;
  let selectedGame = null;
  let selectedAccent = DEFAULT_ACCENT;
  let selectedAccentRgb = { r: 230, g: 230, b: 236 };

  // Fondo del juego enfocado: dos capas alternas que se cruzan con fundido.
  let bgUrls = [null, null];
  let bgViews = [
    { x: 0, y: 0, zoom: 1 },
    { x: 0, y: 0, zoom: 1 },
  ];
  let bgSizes = [
    { w: 0, h: 0 },
    { w: 0, h: 0 },
  ];
  let bgActive = -1;
  let bgKey = null;
  let bgAccentId = null;
  let bgRequest = Promise.resolve();
  let hoverTimer = null;
  let viewport = { w: window.innerWidth, h: window.innerHeight };

  // Encuadre del fondo: se edita sobre el fondo real y se guarda por juego.
  let adjusting = false;
  let adjustGame = null;
  let adjustView = { x: 0, y: 0, zoom: 1 };
  let drag = null;

  let gamepadInfo = null;
  let systemBattery = null;
  let hoverTarget = null;
  let focusTarget = null;
  let contextMenu = null;
  let contextConsole = false;
  let pendingDelete = null;
  let ignoredScan = null;
  let detailOptions = false;
  let detailOptionsTab = null;
  let keyboardOpen = false;
  let keyboardValue = "";
  let keyboardCaret = 0;
  let keyboardTarget = null;
  let keyboardPanel = null;
  let consoleSearchOpen = false;
  let consoleSearchInput = null;
  let consoleBlackout = false;
  let consoleSplash = false;
  let consoleSplashTimer = 0;
  let query = "";
  // Resultado de la consulta SQLite para la cuadrícula de la biblioteca.
  let dbGames = null;
  let dbQuerySeq = 0;
  let dbQueryTimer = 0;

  // Carpetas del usuario: agrupan juegos sin tocar la biblioteca.
  let folders = [];
  let activeFolder = null;
  // En modo consola no hay ficha: el juego activo se resume en el panel inferior.
  let consoleId = null;
  let consoleInfoId = null;
  let consoleInfoTimer = null;
  let consoleTab = "library";
  let consoleGalleryOpen = false;
  let consoleGalleryGameId = null;
  let consoleOptions = null;
  let consoleOptionsOpen = false;
  let consoleOptionsTimer = 0;
  let consoleOptionsTab = null;
  let systemMenuOpen = false;
  let lastHomeAt = 0;
  let folderModal = null;
  let pendingFolderDelete = null;

  // Modo consola: pantalla completa y disposición a distancia de sofá.
  let consoleApplied = null;
  let consoleFullscreen = Promise.resolve();

  let accentMap = {};
  let accentQueue = [];
  let accentWorkers = 0;
  const accentTries = new Map();
  let fatal = null;

  $: queueAccents(games.filter((g) => !accentMap[g.id]));
  $: if (cfg) applyConsoleMode(cfg.console_mode);
  $: setSoundEnabled(cfg?.nav_sounds ?? true);
  $: selectedGame = games.find((g) => g.id === selectedId) ?? null;
  $: if (selectedGame) warmLogo(selectedGame);
  $: if (cfg?.console_mode && consoleId) {
    const game = games.find((g) => g.id === consoleId);
    if (game) warmLogo(game);
  }
  $: runningGame = running ? games.find((g) => g.id === running.id) ?? null : null;
  $: runningInfo = running ? { ...running, art: runningGame?.art ?? null } : null;
  $: lastSession = running
    ? null
    : games
        .filter((g) => g.last_played && g.last_session_min > 0)
        .reduce((best, g) => (!best || g.last_played > best.last_played ? g : best), null);
  $: if (!detailOptions) detailOptionsTab = null;
  $: if (!consoleOptionsOpen) consoleOptionsTab = null;
  $: folderGames = activeFolder
    ? games.filter((g) => (folders.find((folder) => folder.id === activeFolder)?.games ?? []).includes(g.id))
    : games;
  $: visibleGames = sortGames(folderGames, prefs);
  $: consoleGames = sortGames(games, { ...prefs, source: null, platform: null, favorites_only: false });
  $: consoleVisibleGames = consoleTab === "favorites" ? consoleGames.filter((g) => g.favorite) : consoleGames;
  $: consoleMatches = consoleVisibleGames.filter((g) => g.title.toLowerCase().includes(query.trim().toLowerCase()));
  $: displayedGames = cfg?.console_mode ? consoleMatches : dbGames ?? visibleGames;
  $: refreshLibraryQuery(query, prefs, activeFolder, Boolean(cfg?.console_mode), games);
  $: consoleGame = cfg?.console_mode
    ? consoleMatches.find((g) => g.id === consoleId) ?? consoleMatches[0] ?? null
    : null;

  // El resumen de consola espera a que la navegación se detenga: al mantener
  // pulsado el D-pad no debe parpadear con cada juego que pasa por foco.
  $: queueConsoleInfo(cfg?.console_mode, view, consoleId);

  $: consoleInfoGame = cfg?.console_mode
    ? consoleMatches.find((g) => g.id === consoleInfoId) ?? consoleGame
    : null;
  $: if (cfg?.console_mode && focusTarget?.dataset?.gameId) {
    consoleId = focusTarget.dataset.gameId;
    if (view === "library") hoverBackdrop(consoleId);
  }
  let lastConsoleLog = null;
  $: if (cfg?.console_mode && consoleId !== lastConsoleLog) {
    lastConsoleLog = consoleId;
    navLog("console-game", consoleId ?? "");
  }
  $: if (!cfg?.console_mode || view !== "library") consoleGalleryOpen = false;
  $: if (!cfg?.console_mode) systemMenuOpen = false;
  $: if (consoleGalleryOpen && consoleGame?.id !== consoleGalleryGameId) {
    closeConsoleGallery(false);
  }
  $: if (!cfg?.console_mode && keyboardOpen) keyboardOpen = false;
  $: if (!cfg?.console_mode && consoleSearchOpen) consoleSearchOpen = false;
  $: if (consoleOptionsOpen && consoleOptions) {
    clearTimeout(consoleOptionsTimer);
    consoleOptionsTimer = 0;
    const updated = games.find((g) => g.id === consoleOptions.id);
    if (updated && updated !== consoleOptions) consoleOptions = updated;
  }
  $: if (!consoleOptionsOpen && consoleOptions) {
    const id = consoleOptions.id;
    focusCard(id);
    clearTimeout(consoleOptionsTimer);
    consoleOptionsTimer = setTimeout(() => {
      consoleOptionsTimer = 0;
      if (!consoleOptionsOpen) consoleOptions = null;
    }, 260);
  }
  $: if (activeFolder && !folders.some((folder) => folder.id === activeFolder)) activeFolder = null;
  $: favoritePool = games.filter((g) => g.favorite);
  $: favoriteGames = orderByIds(
    visibleGames.filter((g) => g.favorite),
    prefs.rail_order ?? []
  );
  $: if (view === "detail" && selectedGame) loadSelected(selectedGame.id);
  $: layer0 = adjusting && bgActive === 0 ? adjustView : bgViews[0];
  $: layer1 = adjusting && bgActive === 1 ? adjustView : bgViews[1];
  $: style0 = backdropStyle(layer0, bgSizes[0], viewport);
  $: style1 = backdropStyle(layer1, bgSizes[1], viewport);
  $: effectAccent =
    cfg?.background_colors === "accent"
      ? bgAccentId
        ? accentMap[bgAccentId] ?? DEFAULT_ACCENT
        : selectedAccent ?? DEFAULT_ACCENT
      : DEFAULT_ACCENT;
  $: raysColor = cfg?.background_colors === "accent" ? effectAccent : DEFAULT_ACCENT;
  $: auroraStops = cfg?.background_colors === "accent" ? accentStops(effectAccent) : NEUTRAL_STOPS;
  $: ghostColor = cfg?.background_colors === "accent" ? effectAccent : "#c3c7d6";
  $: terminalTint = cfg?.background_colors === "accent" ? effectAccent : "#c3c7d6";
  $: effectPalette =
    cfg?.background_colors === "accent"
      ? [
          mixHex(effectAccent, "#08080b", 0.45),
          effectAccent,
          mixHex(effectAccent, "#ffffff", 0.45),
          mixHex(effectAccent, "#ffffff", 0.75),
          "#ffffff",
        ]
      : ["#3b3f52", "#7b819a", "#b9bfd0", "#e8ebf3", "#ffffff"];
  $: effectFps = cfg?.background_fps ?? 30;
  $: gameBackgroundPaused =
    Boolean(running) && cfg?.background_on_game === "pause";
  $: backgroundPaused = bgActive >= 0 || gameBackgroundPaused;
  $: if (view !== "detail" && detailOptions) detailOptions = false;
  $: gamepadHints = buildHoverHints(hoverTarget ?? focusTarget, gamepadInfo, cfg, $t, {
    view,
    contextMenu,
    pendingDelete,
    detailOptions,
    adjusting,
    consoleSearch: consoleSearchOpen,
  });

  function clamp(value, min, max) {
    return Math.min(max, Math.max(min, value));
  }

  function gameView(game) {
    return {
      x: clamp(Number(game?.bg_x ?? 0), -1, 1),
      y: clamp(Number(game?.bg_y ?? 0), -1, 1),
      zoom: clamp(Number(game?.bg_zoom ?? 1), 1, 4),
    };
  }

  function coverSize(size, boxW, boxH) {
    if (!size?.w || !size?.h || !boxW || !boxH) return { w: boxW, h: boxH };
    const scale = Math.max(boxW / size.w, boxH / size.h);
    return { w: size.w * scale, h: size.h * scale };
  }

  function backdropStyle(view, size, viewport) {
    const cover = coverSize(size, viewport.w, viewport.h);
    const scale = (size.w ? cover.w / size.w : 1) * view.zoom;
    const maxX = Math.max(0, (cover.w * view.zoom - viewport.w) / 2);
    const maxY = Math.max(0, (cover.h * view.zoom - viewport.h) / 2);
    const tx = (view.x ?? 0) * maxX;
    const ty = (view.y ?? 0) * maxY;
    return `transform: translate(-50%, -50%) translate(${tx}px, ${ty}px) scale(${scale});`;
  }

  function refreshLibraryQuery(search, p, folderId, consoleMode, _library) {
    clearTimeout(dbQueryTimer);
    if (consoleMode || !cfg) return;
    dbQueryTimer = setTimeout(() => runLibraryQuery(search, p, folderId), 80);
  }

  async function runLibraryQuery(search, p, folderId) {
    const token = ++dbQuerySeq;
    try {
      const result = await invoke("library_query", {
        query: {
          text: search,
          source: p.source,
          platform: p.platform,
          favoritesOnly: p.favorites_only,
          sort: p.sort,
          folderId,
          libraryOrder: p.library_order ?? [],
        },
      });
      if (token === dbQuerySeq) dbGames = result;
    } catch {}
  }

  function sortGames(list, p) {
    let out = [...list];
    if (p.source) {
      // «Carpetas» reúne lo escaneado en carpetas y los accesos de escritorio.
      const folders = p.source === "folders";
      out = out.filter((g) =>
        folders ? g.source === "manual" || g.source === "desktop" : g.source === p.source
      );
    }
    if (p.platform) out = out.filter((g) => g.platform === p.platform);
    if (p.favorites_only) out = out.filter((g) => g.favorite);
    if (p.sort === "manual") return orderByIds(out, p.library_order ?? []);
    out.sort((a, b) => {
      switch (p.sort) {
        case "name": return a.title.localeCompare(b.title);
        case "recent": return (b.last_played ?? 0) - (a.last_played ?? 0);
        case "playtime": return b.playtime_min - a.playtime_min;
        case "size": return (b.size_bytes ?? 0) - (a.size_bytes ?? 0);
        default: return 0;
      }
    });
    return out;
  }

  function pushToast(msg) {
    toasts = [...toasts, msg];
    setTimeout(() => { toasts = toasts.slice(1); }, 3500);
  }

  async function loadSelected(id) {
    showBackdrop(id);
    try {
      const rgb = await invoke("accent", { id, preferLogo: true });
      selectedAccentRgb = rgb;
      selectedAccent = rgbToHex(rgb.r, rgb.g, rgb.b);
    } catch {}
  }

  // La capa nueva solo se muestra cuando su imagen ya está decodificada:
  // así el fundido no deja un fotograma vacío entre juegos.
  async function setBackdrop(url, view = { x: 0, y: 0, zoom: 1 }) {
    if (!url) {
      navLog("backdrop:clear");
      bgActive = -1;
      return;
    }
    if (bgActive >= 0 && bgUrls[bgActive] === url) {
      const active = bgActive;
      bgViews = active === 0 ? [view, bgViews[1]] : [bgViews[0], view];
      return;
    }
    const next = bgActive === 0 ? 1 : 0;
    bgUrls = next === 0 ? [url, bgUrls[1]] : [bgUrls[0], url];
    bgViews = next === 0 ? [view, bgViews[1]] : [bgViews[0], view];
    const image = new Image();
    const decodeStarted = performance.now();
    image.src = url;
    await image.decode().catch(() => {});
    navLog("backdrop:decode", `${(performance.now() - decodeStarted).toFixed(1)}ms ${image.naturalWidth}x${image.naturalHeight}`);
    if (bgUrls[next] !== url) return;
    const size = { w: image.naturalWidth, h: image.naturalHeight };
    bgSizes = next === 0 ? [size, bgSizes[1]] : [bgSizes[0], size];
    bgActive = next;
  }

  function showBackdrop(id, force = false) {
    if (!force && id === bgKey) return bgRequest;
    bgRequest = loadBackdrop(id, force);
    return bgRequest;
  }

  async function loadBackdrop(id, force = false) {
    clearTimeout(hoverTimer);
    bgKey = id;
    if (!id) {
      await setBackdrop(null);
      return;
    }
    bgAccentId = id;
    navLog("backdrop:load", id);
    let url = await invoke("backdrop", { id }).catch(() => null);
    if (force && url) {
      url = `${url}${url.includes("?") ? "&" : "?"}t=${Date.now()}`;
    }
    navLog("backdrop:url", `${id} ${url ? "ok" : "none"}`);
    if (id !== bgKey) return;
    const game = games.find((g) => g.id === id);
    await setBackdrop(url, game ? gameView(game) : { x: 0, y: 0, zoom: 1 });
  }

  function queueConsoleInfo(active, currentView, id) {
    clearTimeout(consoleInfoTimer);
    if (!active || currentView !== "library" || !id) {
      consoleInfoId = null;
      return;
    }
    if (id === consoleInfoId) return;
    consoleInfoTimer = setTimeout(() => {
      if (cfg?.console_mode && view === "library" && consoleId === id) consoleInfoId = id;
    }, CONSOLE_SETTLE_DELAY);
  }

  // Retrasa la carga del fondo mientras el ratón barre varias tarjetas.
  // Al salir se conserva o se limpia según la configuración.
  function hoverBackdrop(id) {
    clearTimeout(hoverTimer);
    if (!id) {
      if (cfg?.bg_clear_on_leave && view === "library") {
        hoverTimer = setTimeout(() => {
          if (view === "library") showBackdrop(null);
        }, 80);
      }
      return;
    }
    const game = games.find((g) => g.id === id);
    if (game) warmLogo(game);
    if (id === bgKey) return;
    const delay = cfg?.console_mode ? CONSOLE_SETTLE_DELAY : 60;
    navLog("backdrop:schedule", `${id} ${delay}ms`);
    hoverTimer = setTimeout(() => showBackdrop(id), delay);
  }

  // En la ficha manda el fondo del juego abierto: el rail no lo cambia.
  function hoverRail(game) {
    if (view !== "detail") hoverBackdrop(game ? game.id : null);
  }

  // Ajuste del fondo: se entra desde la ficha y se guarda por juego.
  async function startAdjust(game) {
    if (!game) return;
    if (bgKey !== game.id) await showBackdrop(game.id);
    else await bgRequest;
    if (bgActive < 0) {
      pushToast($t("background.noBackground"));
      return;
    }
    adjustGame = game;
    adjustView = gameView(game);
    adjusting = true;
  }

  function cancelAdjust() {
    adjusting = false;
    adjustGame = null;
    drag = null;
  }

  function resetAdjust() {
    adjustView = { x: 0, y: 0, zoom: 1 };
  }

  async function saveAdjust() {
    if (!adjustGame) return;
    const view = { ...adjustView };
    try {
      await invoke("set_backdrop_view", {
        id: adjustGame.id,
        x: view.x,
        y: view.y,
        zoom: view.zoom,
      });
      if (bgActive >= 0) {
        const active = bgActive;
        bgViews = active === 0 ? [view, bgViews[1]] : [bgViews[0], view];
      }
      pushToast($t("background.saved"));
      adjusting = false;
      adjustGame = null;
      drag = null;
    } catch (e) {
      pushToast(String(e));
    }
  }

  function panBy(dx, dy) {
    const cover = coverSize(bgSizes[bgActive], viewport.w, viewport.h);
    const maxX = (cover.w * adjustView.zoom - viewport.w) / 2;
    const maxY = (cover.h * adjustView.zoom - viewport.h) / 2;
    adjustView = {
      ...adjustView,
      x: maxX > 0 ? clamp(adjustView.x + dx / maxX, -1, 1) : 0,
      y: maxY > 0 ? clamp(adjustView.y + dy / maxY, -1, 1) : 0,
    };
  }

  function zoomBy(deltaY) {
    const factor = Math.exp(-deltaY * 0.0015);
    adjustView = { ...adjustView, zoom: clamp(adjustView.zoom * factor, 1, 4) };
  }

  function adjustPointerDown(e) {
    if (e.button !== 0) return;
    drag = { id: e.pointerId, x: e.clientX, y: e.clientY };
    e.currentTarget.setPointerCapture?.(e.pointerId);
  }

  function adjustPointerMove(e) {
    if (!drag || e.pointerId !== drag.id) return;
    const dx = e.clientX - drag.x;
    const dy = e.clientY - drag.y;
    drag = { ...drag, x: e.clientX, y: e.clientY };
    panBy(dx, dy);
  }

  function adjustPointerUp(e) {
    if (!drag || e.pointerId !== drag.id) return;
    drag = null;
    e.currentTarget.releasePointerCapture?.(e.pointerId);
  }

  function wheelZoom(node) {
    const handler = (event) => {
      event.preventDefault();
      zoomBy(event.deltaY);
    };
    node.addEventListener("wheel", handler, { passive: false });
    return {
      destroy() {
        node.removeEventListener("wheel", handler);
      },
    };
  }

  async function warmLogo(game) {
    const path = game?.art?.logo;
    if (!path) return;
    const known = mediaBox(path, LOGO_WIDTH);
    const ok = await warmMedia(path, LOGO_WIDTH);
    if (known || !ok || !mediaBase) return;
    await preloadImage(mediaUrl(mediaBase, path, LOGO_WIDTH), `${path}|${LOGO_WIDTH}`);
  }

  // Prepara los fondos de la primera pantalla para que el primer hover sea inmediato.
  async function warmBackdrops() {
    navLog("warm-backdrops:start", `games=${Math.min(games.length, 20)}`);
    for (const g of games.slice(0, 20)) {
      warmLogo(g);
      if (!g.art?.background && !g.art?.hero && !g.art?.cover && g.rawg_id == null) continue;
      await invoke("backdrop", { id: g.id }).catch(() => null);
    }
    navLog("warm-backdrops:done");
  }

  function queueAccents(list) {
    const queued = new Set(accentQueue);
    for (const g of list) {
      if (queued.has(g.id)) continue;
      accentQueue.push(g.id);
      queued.add(g.id);
    }
    pumpAccents();
  }

  // Pocos a la vez: cada análisis sin caché decodifica una imagen en el backend.
  function pumpAccents() {
    while (accentWorkers < 4 && accentQueue.length > 0) {
      const id = accentQueue.shift();
      accentWorkers++;
      invoke("accent", { id, preferLogo: false })
        .then((rgb) => { accentMap = { ...accentMap, [id]: rgbToHex(rgb.r, rgb.g, rgb.b) }; })
        // Un backend que se reinicia en dev no debe dejar el juego sin acento.
        .catch(() => {
          const tries = (accentTries.get(id) ?? 0) + 1;
          accentTries.set(id, tries);
          if (tries > 3) accentMap = { ...accentMap, [id]: DEFAULT_ACCENT };
          else setTimeout(() => { accentQueue.push(id); pumpAccents(); }, 600 * tries);
        })
        .finally(() => { accentWorkers--; pumpAccents(); });
    }
  }

  onMount(() => {
    navLog("session-start", `console=${Boolean(cfg?.console_mode)} games=${games.length}`);
    let lastFrame = performance.now();
    let raf = 0;
    const tick = (now) => {
      const gap = now - lastFrame;
      if (gap > 100) navLog("frame-gap", `${Math.round(gap)}ms`);
      lastFrame = now;
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  });

  onMount(() => {
    let disposed = false;
    const unlisteners = [];

    async function bind(event, handler) {
      const off = await listen(event, handler);
      if (disposed) off();
      else unlisteners.push(off);
    }

    (async () => {
      try {
        const b = await invoke("bootstrap");
        cfg = b.cfg;
        locale.set(cfg.lang);
        prefs = withViewPrefs(b.prefs);
        games = b.games;
        folders = b.folders ?? [];
        accentMap = Object.fromEntries(
          Object.entries(b.accents ?? {}).map(([id, c]) => [id, rgbToHex(c.r, c.g, c.b)])
        );
        protons = b.protons;
        mediaBase = b.media_base;
        dataDir = b.data_dir;
        os = b.os;
        hyprland = Boolean(b.hyprland);
        busy = b.busy;
        running = b.running ?? null;
        minecraft = b.minecraft ?? null;
        log = b.log;
        cloud = b.cloud ?? null;
        navLog("bootstrap", `games=${games.length} console=${Boolean(cfg?.console_mode)}`);
      } catch (e) {
        fatal = String(e);
        return;
      }
      if (disposed) return;

      try {
        await Promise.all([
          bind("library", (e) => applyLibrary(e.payload)),
          bind("folders", (e) => { folders = e.payload ?? []; }),
          bind("prefs", (e) => { if (e.payload) prefs = withViewPrefs(e.payload); }),
          bind("config", (e) => { if (e.payload) cfg = e.payload; }),
          bind("cloud-status", (e) => { if (e.payload) cloud = e.payload; }),
          bind("busy", (e) => { busy = e.payload; }),
          bind("running", (e) => { running = e.payload ?? null; }),
          bind("log", (e) => { log = e.payload; }),
          bind("toast", (e) => { pushToast(e.payload); }),
          bind("gamepad-info", (e) => { gamepadInfo = e.payload; }),
          bind("gamepad", (e) => { handleGamepad(e.payload); }),
        ]);
      } catch (e) {
        fatal = String(e);
        return;
      }

      if (!disposed) {
        if (cfg?.console_mode) focusFirstConsoleCard();
        setTimeout(warmBackdrops, 1200);
      }
    })();

    return () => {
      disposed = true;
      for (const off of unlisteners) off();
      unlisteners.length = 0;
    };
  });

  onMount(() => {
    let disposed = false;
    let unlisten = null;
    (async () => {
      try {
        const off = await onOpenUrl((urls) => {
          for (const url of urls ?? []) handleAuthUrl(url);
        });
        if (disposed) {
          off();
          return;
        }
        unlisten = off;
        const current = await getCurrentDeepLink();
        if (Array.isArray(current)) {
          for (const url of current) handleAuthUrl(url);
        }
      } catch {}
    })();
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  });

  onMount(() => {
    const onPointerDown = (e) => {
      if (cfg?.console_mode && isTextField(e.target)) openVirtualKeyboard(e.target);
      clearFocus();
      focusTarget = null;
    };
    const onPointerOver = (e) => {
      const target = gamepadActionTarget(e.target);
      if (target) hoverTarget = target;
    };
    const onPointerOut = (e) => {
      if (!hoverTarget) return;
      const to = e.relatedTarget instanceof Element ? e.relatedTarget : null;
      if (to && (hoverTarget.contains(to) || gamepadActionTarget(to) === hoverTarget)) return;
      hoverTarget = null;
    };
    const onFocusIn = (e) => {
      // Los campos de texto no son "acciones" del mando: el teclado se abre
      // al pulsar sobre ellos o al confirmar, no solo al recibir el foco.
      if (isTextField(e.target)) {
        if (cfg?.console_mode) {
          focusTarget = e.target;
          navLog("focus-in", "", e.target);
        }
        return;
      }
      const target = gamepadActionTarget(e.target);
      if (!target?.classList.contains("gp-focus")) return;
      focusTarget = target;
      navLog("focus-in", "", target);
    };
    const onFocusOut = (e) => {
      if (!focusTarget) return;
      const to = e.relatedTarget instanceof Element ? e.relatedTarget : null;
      if (to && (focusTarget.contains(to) || gamepadActionTarget(to) === focusTarget)) return;
      navLog("focus-out", "", focusTarget);
      focusTarget = null;
    };
    // El cursor se esconde al dejar de moverse el ratón.
    let cursorTimer = setTimeout(showCursorIdle, 3000);
    const onPointerMove = () => {
      document.body.classList.remove("cursor-idle");
      clearTimeout(cursorTimer);
      cursorTimer = setTimeout(showCursorIdle, 3000);
    };
    window.addEventListener("pointerdown", onPointerDown, { passive: true });
    window.addEventListener("pointerover", onPointerOver, { passive: true });
    window.addEventListener("pointerout", onPointerOut, { passive: true });
    window.addEventListener("pointermove", onPointerMove, { passive: true });
    window.addEventListener("wheel", onPointerMove, { passive: true });
    window.addEventListener("focusin", onFocusIn);
    window.addEventListener("focusout", onFocusOut);
    return () => {
      clearTimeout(cursorTimer);
      document.body.classList.remove("cursor-idle");
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("pointerover", onPointerOver);
      window.removeEventListener("pointerout", onPointerOut);
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("wheel", onPointerMove);
      window.removeEventListener("focusin", onFocusIn);
      window.removeEventListener("focusout", onFocusOut);
    };
  });

  function showCursorIdle() {
    document.body.classList.add("cursor-idle");
  }

  function isTextField(element) {
    if (!(element instanceof HTMLElement)) return false;
    if (element instanceof HTMLTextAreaElement) return true;
    if (!(element instanceof HTMLInputElement)) return false;
    return ["text", "search", "number", "email", "url", "password"].includes(element.type);
  }

  function openVirtualKeyboard(target) {
    keyboardTarget = target;
    keyboardValue = target.value ?? "";
    keyboardCaret = typeof target.selectionStart === "number"
      ? Math.min(target.selectionStart, keyboardValue.length)
      : keyboardValue.length;
    keyboardOpen = true;
  }

  function closeVirtualKeyboard() {
    keyboardOpen = false;
    keyboardTarget = null;
  }

  async function closeKeyboard() {
    const forSearch = keyboardTarget === consoleSearchInput;
    const hasQuery = Boolean((consoleSearchInput?.value ?? "").trim());
    closeVirtualKeyboard();
    if (forSearch && consoleSearchOpen) {
      if (!hasQuery) {
        await closeConsoleSearch();
        return;
      }
      await tick();
      if (consoleSearchInput?.isConnected) focusElement(consoleSearchInput);
    }
  }

  function consoleSearchSlide(_node, { duration = 180 } = {}) {
    return {
      duration,
      css: (_t, u) => {
        const dy = -14 * u;
        return `transform: translate(-50%, calc(-50% + ${dy}px));`;
      },
    };
  }

  async function openConsoleSearch() {
    if (!cfg?.console_mode || view !== "library") return;
    consoleSearchOpen = true;
    await tick();
    const input = consoleSearchInput;
    if (!input) return;
    focusElement(input);
    openVirtualKeyboard(input);
  }

  function resetConsoleSearch() {
    if (keyboardTarget === consoleSearchInput) closeVirtualKeyboard();
    consoleSearchOpen = false;
    query = "";
  }

  async function closeConsoleSearch() {
    if (!consoleSearchOpen) return;
    resetConsoleSearch();
    await tick();
    const tab = document.querySelector(".console-tabs .console-tab.active")
      ?? document.querySelector(".console-tab");
    if (tab) focusElement(tab);
  }

  function typeVirtualKeyboard(value, caret = value.length) {
    if (value !== keyboardValue) playSound("type");
    keyboardValue = value;
    keyboardCaret = caret;
    if (keyboardTarget?.isConnected) {
      keyboardTarget.value = value;
      try {
        keyboardTarget.setSelectionRange(caret, caret);
      } catch {
        // Algunos tipos de input (número) no permiten selección de texto.
      }
      keyboardTarget.dispatchEvent(new Event("input", { bubbles: true }));
    }
  }

  onMount(() => {
    async function refresh() {
      systemBattery = await invoke("system_battery").catch(() => null);
    }
    refresh();
    const timer = setInterval(refresh, 60_000);
    return () => clearInterval(timer);
  });

  let focusTimer = 0;

  function lastVisible(selector) {
    const list = [...document.querySelectorAll(selector)].filter(isVisible);
    return list.length ? list[list.length - 1] : null;
  }

  function gamepadScope() {
    return lastVisible(".modal-backdrop")
      ?? lastVisible(".context-menu")
      ?? (isVisible(document.querySelector(".bg-adjust-bar")) ? document.querySelector(".bg-adjust-bar") : null)
      ?? document.querySelector(".shell");
  }

  function consoleCards() {
    const grid = document.querySelector(".card-grid");
    return grid ? [...grid.querySelectorAll(".game-card")].filter(isVisible) : [];
  }

  async function focusFirstConsoleCard() {
    await tick();
    const first = consoleCards()[0];
    if (!first) return;
    consoleId = first.dataset.gameId ?? null;
    focusElement(first);
  }

  function consoleZone(el) {
    if (!(el instanceof Element)) return null;
    if (el.closest(".gallery")) return "lightbox";
    if (el.closest(".console-gallery")) return "gallery";
    if (el.closest(".console-search")) return "search";
    if (el.closest(".console-topbar")) return "topbar";
    if (el.closest(".profile")) return "profile";
    if (el.closest(".card-grid")) return "cards";
    if (el.closest(".console-side")) return "info";
    if (el.closest(".options-modal .side-nav")) return "options-nav";
    if (el.closest(".options-modal .side-pane")) return "options-content";
    if (el.closest(".settings-nav")) return "settings-nav";
    if (el.closest(".settings-pane")) return "settings-content";
    return null;
  }

  function focusSettingsCategory() {
    const nav = document.querySelector(".settings-nav");
    const target = nav?.querySelector("button.active") ?? nav?.querySelector("button");
    if (!target) return false;
    focusElement(target);
    return true;
  }

  function focusProfileContent() {
    const profile = document.querySelector(".profile");
    const first = profile ? focusables(profile)[0] : null;
    if (!first) return false;
    focusElement(first);
    return true;
  }

  function focusSettingsCategorySoon() {
    clearTimeout(focusTimer);
    focusTimer = setTimeout(() => {
      focusTimer = 0;
      focusSettingsCategory();
    }, 80);
  }

  function focusSettingsContent() {
    const pane = document.querySelector(".settings-pane > .side-pane");
    const first = pane ? focusables(pane)[0] : null;
    if (first) focusElement(first);
    return true;
  }

  // Agrupa los controles por filas visuales para que abajo/arriba recorran
  // siempre el siguiente campo, sin depender de la geometría espacial.
  function settingsRows(pane) {
    const entries = focusables(pane).map((el) => ({ el, rect: el.getBoundingClientRect() }));
    entries.sort((a, b) => a.rect.top - b.rect.top || a.rect.left - b.rect.left);
    const rows = [];
    for (const entry of entries) {
      const row = rows[rows.length - 1];
      if (row) {
        const overlap = Math.min(row.bottom, entry.rect.bottom) - Math.max(row.top, entry.rect.top);
        const minHeight = Math.min(row.bottom - row.top, entry.rect.height);
        if (overlap > minHeight * 0.55) {
          row.top = Math.min(row.top, entry.rect.top);
          row.bottom = Math.max(row.bottom, entry.rect.bottom);
          row.items.push(entry);
          continue;
        }
      }
      rows.push({ top: entry.rect.top, bottom: entry.rect.bottom, items: [entry] });
    }
    for (const row of rows) row.items.sort((a, b) => a.rect.left - b.rect.left);
    return rows;
  }

  function nearestInSettingsRow(row, fromRect) {
    const x = fromRect.left + fromRect.width / 2;
    let best = row.items[0];
    let bestDistance = Infinity;
    for (const item of row.items) {
      const center = item.rect.left + item.rect.width / 2;
      const distance = Math.abs(center - x);
      if (distance < bestDistance) {
        best = item;
        bestDistance = distance;
      }
    }
    return best;
  }

  function navigateRows(pane, direction, active) {
    const rows = settingsRows(pane);
    if (!rows.length) return false;
    const activeRect = active.getBoundingClientRect();
    const rowIndex = rows.findIndex((row) => row.items.some((item) => item.el === active));
    if (rowIndex === -1) return false;

    if (direction === "up") {
      if (rowIndex === 0) return false;
      focusElement(nearestInSettingsRow(rows[rowIndex - 1], activeRect).el);
      return true;
    }
    if (direction === "down") {
      if (rowIndex >= rows.length - 1) return true;
      focusElement(nearestInSettingsRow(rows[rowIndex + 1], activeRect).el);
      return true;
    }
    if (direction === "left" || direction === "right") {
      const row = rows[rowIndex];
      const index = row.items.findIndex((item) => item.el === active);
      if (index === -1) return false;
      const next = clamp(index + (direction === "left" ? -1 : 1), 0, row.items.length - 1);
      if (next === index) return false;
      focusElement(row.items[next].el);
      return true;
    }
    return false;
  }

  function navigateSettingsContent(direction, active) {
    const pane = active.closest(".settings-pane > .side-pane");
    return pane ? navigateRows(pane, direction, active) : false;
  }

  function focusOptionsTab() {
    const tab = document.querySelector(".options-modal .side-nav button.active")
      ?? document.querySelector(".options-modal .side-nav button");
    if (!tab) return false;
    focusElement(tab);
    return true;
  }

  function focusOptionsContent() {
    const pane = document.querySelector(".options-modal .side-pane");
    const first = pane ? focusables(pane)[0] : null;
    if (!first) return false;
    focusElement(first);
    return true;
  }

  function stepSettingsTab(step) {
    const tabs = [...document.querySelectorAll(".settings-nav button")].filter(isVisible);
    if (!tabs.length) return false;
    const active = document.activeElement instanceof Element
      ? document.activeElement.closest(".settings-nav button")
      : null;
    const index = active ? tabs.indexOf(active) : -1;
    const target = index === -1
      ? (step > 0 ? 0 : tabs.length - 1)
      : clamp(index + step, 0, tabs.length - 1);
    tabs[target].click();
    focusElement(tabs[target]);
    return true;
  }

  function focusNearest(selector, from) {
    const items = [...document.querySelectorAll(selector)].filter(isVisible);
    if (!items.length) return false;
    const rect = from?.getBoundingClientRect?.();
    const x = rect ? rect.left + rect.width / 2 : null;
    let best = items[0];
    if (x !== null) {
      let bestDistance = Infinity;
      for (const item of items) {
        const box = item.getBoundingClientRect();
        const distance = Math.abs(box.left + box.width / 2 - x);
        if (distance < bestDistance) {
          best = item;
          bestDistance = distance;
        }
      }
    }
    focusElement(best);
    return true;
  }

  async function openConsoleGallery() {
    if (!consoleGame) return;
    navLog("console-gallery:open", consoleGame.id);
    consoleGalleryGameId = consoleGame.id;
    consoleGalleryOpen = true;
    await tick();
    if (!consoleGalleryOpen) return;
    const thumb = [...document.querySelectorAll(".console-shot-thumb")].filter(isVisible)[0];
    const target = thumb ?? document.querySelector(".console-gallery");
    if (target) focusElement(target);
    if (!thumb) focusGalleryFirstThumb();
  }

  function focusGalleryFirstThumb(attempt = 0) {
    if (!consoleGalleryOpen) return;
    const box = document.querySelector(".console-gallery");
    if (!box || document.activeElement !== box) return;
    const thumb = [...box.querySelectorAll(".console-shot-thumb")].filter(isVisible)[0];
    if (thumb) {
      focusElement(thumb);
      return;
    }
    if (attempt < 20) setTimeout(() => focusGalleryFirstThumb(attempt + 1), 200);
  }

  function closeConsoleGallery(refocus = false) {
    navLog("console-gallery:close", `refocus=${refocus}`);
    consoleGalleryOpen = false;
    consoleGalleryGameId = null;
    if (!refocus) return;
    const card = [...document.querySelectorAll(".game-card")]
      .find((el) => el.dataset.gameId === consoleId) ?? consoleCards()[0];
    if (card) focusElement(card);
  }

  function closeConsoleGalleryOutside(event) {
    if (!cfg?.console_mode || !consoleGalleryOpen) return;
    const target = event.target;
    if (target instanceof Element && target.closest(".console-gallery, .gallery")) return;
    closeConsoleGallery(false);
  }

  // Navegación exclusiva por zonas: la cabecera no salta a las tarjetas al
  // moverse lateralmente y la fila de juegos no abandona su zona.
  function navigateConsole(direction) {
    const active = document.activeElement instanceof Element ? document.activeElement : null;
    const zone = consoleZone(active);
    navLog("console-nav", `${direction} zone=${zone ?? "none"}`);
    if (!zone) return false;

    if (zone === "lightbox") {
      const dialog = active.closest(".gallery");
      if (!dialog) return false;
      if (direction !== "up") navigate(direction, dialog, view);
      return true;
    }

    if (zone === "search") {
      if (direction === "down") focusFirstConsoleCard();
      return true;
    }

    if (zone === "topbar") {
      if (direction === "up") {
        openConsoleSearch();
      } else if (direction === "left" || direction === "right") {
        const bar = active.closest(".console-topbar");
        if (bar) navigate(direction, bar, view);
      } else if (direction === "down") {
        if (view === "settings") focusSettingsCategory();
        else if (view === "profile") focusProfileContent();
        else focusNearest(".card-grid .game-card", active);
      }
      return true;
    }

    if (zone === "profile") {
      const root = active.closest(".profile") ?? document.querySelector(".profile");
      if (!root) return false;
      const before = document.activeElement;
      navigate(direction, root, "profile");
      if (direction === "up" && document.activeElement === before) {
        focusNearest(".console-topbar button", active);
      }
      return true;
    }

    if (zone === "options-nav") {
      const nav = active.closest(".side-nav");
      if (!nav) return false;
      if (direction === "right") focusOptionsContent();
      else if (direction === "up" || direction === "down") navigate(direction, nav, view);
      return true;
    }

    if (zone === "options-content") {
      const pane = active.closest(".side-pane");
      const moved = pane ? navigateRows(pane, direction, active) : false;
      if (!moved && (direction === "left" || direction === "up")) focusOptionsTab();
      return true;
    }

    if (zone === "settings-nav") {
      const nav = active.closest(".settings-nav");
      if (!nav) return false;
      if (direction === "down") {
        focusSettingsContent();
      } else if (direction === "up") {
        focusNearest(".console-tabs button", active);
      } else {
        navigate(direction, nav, view);
      }
      return true;
    }

    if (zone === "settings-content") {
      const moved = navigateSettingsContent(direction, active);
      if (!moved && direction === "up") focusSettingsCategory();
      return true;
    }

    if (zone === "cards") {
      if (direction === "left" || direction === "right") {
        const grid = active.closest(".card-grid");
        if (grid) navigate(direction, grid, view);
      } else if (direction === "up") {
        focusNearest(".console-topbar button", active);
      } else if (direction === "down") {
        openConsoleGallery();
      }
      return true;
    }

    if (zone === "gallery") {
      if (direction === "up") {
        if (!document.querySelector(".gallery")) closeConsoleGallery(true);
      } else if (direction === "left" || direction === "right") {
        if (active.matches(".console-shot-thumb")) {
          navigate(direction, active.closest(".console-gallery-row"), view);
        } else {
          const thumbs = [...document.querySelectorAll(".console-shot-thumb")].filter(isVisible);
          if (thumbs.length) focusElement(direction === "left" ? thumbs[thumbs.length - 1] : thumbs[0]);
        }
      }
      return true;
    }

    if (zone === "info") {
      if (direction === "up") focusNearest(".card-grid .game-card", active);
      return true;
    }

    return false;
  }

  function stepConsoleCard(step) {
    if (!cfg?.console_mode || view !== "library") return false;
    const cards = consoleCards();
    if (!cards.length) return false;
    const active = document.activeElement instanceof Element ? document.activeElement.closest(".game-card") : null;
    const index = active ? cards.indexOf(active) : -1;
    const target = index === -1 ? (step > 0 ? 0 : cards.length - 1) : clamp(index + step, 0, cards.length - 1);
    focusElement(cards[target]);
    return true;
  }

  function focusCard(id) {
    if (!id) return;
    setTimeout(() => {
      const card = [...document.querySelectorAll(".game-card")].find((el) => el.dataset.gameId === id);
      if (card && isVisible(card)) focusElement(card);
    }, 80);
  }

  function refocusSoon() {
    clearTimeout(focusTimer);
    focusTimer = setTimeout(() => {
      focusTimer = 0;
      ensureFocus(gamepadScope(), view);
    }, 80);
  }

  function gamepadActionTarget(node) {
    if (!(node instanceof Element)) return null;
    const target = node.closest("[data-gamepad-action], button, .game-card, [role='button'], a[href]");
    if (!target || !isVisible(target)) return null;
    if (target.disabled || target.getAttribute("aria-disabled") === "true") return null;
    return target;
  }

  function gamepadHintLabel(target, translate) {
    const custom = target.dataset.gamepadLabel;
    if (custom) return custom;
    const aria = target.getAttribute("aria-label");
    if (aria) return aria;
    let text = (target.textContent ?? "").replace(/\s+/g, " ").trim();
    if (!text && target instanceof HTMLElement) {
      const label = target.closest("label");
      text = (label?.textContent ?? "").replace(/\s+/g, " ").trim();
    }
    if (!text) return translate("gamepad.select");
    return text.length > 32 ? `${text.slice(0, 31)}…` : text;
  }

  function backHintLabel(translate, context) {
    if (
      context.contextMenu
      || context.pendingDelete
      || context.detailOptions
      || lastVisible(".context-menu")
      || lastVisible(".modal-backdrop")
      || context.consoleSearch
    ) {
      return translate("common.close");
    }
    if (context.adjusting) return translate("common.cancel");
    if (context.view !== "library") return translate("titlebar.back");
    return null;
  }

  function buildHoverHints(target, info, config, translate, context = {}) {
    if (!target?.isConnected || !info?.name || !config?.gamepad_enabled) return [];
    const items = [];
    const seen = new Set();
    const push = (action, button, label) => {
      if (!button || button === "none" || seen.has(action)) return;
      seen.add(action);
      items.push({ action, button, label });
    };
    const action = target.dataset.gamepadAction || "confirm";
    push(action, info.bindings?.[action], gamepadHintLabel(target, translate));
    if (target.dataset.gamepadContext === "true") {
      push("context", info.bindings?.context, translate("gamepad.options"));
    }
    const backLabel = backHintLabel(translate, context);
    if (backLabel) push("back", info.bindings?.back, backLabel);
    return items;
  }

  // Los desplegables viven en <body>, fuera del shell: se navegan aparte.
  function navigateMenu(direction) {
    const menu = lastVisible(".dropdown-menu:not(.dropdown-sub)");
    if (!menu) return false;
    const sub = lastVisible(".dropdown-sub");
    const active = document.activeElement;
    if (sub && active instanceof Element && sub.contains(active)) {
      if (direction === "left") {
        const opener = menu.querySelector(`[data-option="${sub.dataset.opener}"]`);
        if (opener) {
          focusElement(opener);
          return true;
        }
      }
      navigate(direction, sub, view);
      return true;
    }
    if (active instanceof Element && menu.contains(active)) {
      if (direction === "right" && sub && currentFocus(menu)?.dataset.option === sub.dataset.opener) {
        const first = focusables(sub)[0];
        if (first) {
          focusElement(first);
          return true;
        }
      }
      navigate(direction, menu, view);
      return true;
    }
    const first = focusables(menu)[0];
    if (first) {
      focusElement(first);
      return true;
    }
    return false;
  }

  let lastNav = { nav: null, at: 0 };

  function handleGamepad(nav) {
    // Home/Guide funciona incluso con el launcher en segundo plano.
    if (nav === "home") {
      handleHomeButton();
      return;
    }
    // El resto del mando pertenece al juego mientras el launcher no tiene el foco.
    if (!document.hasFocus()) return;
    const now = performance.now();
    const action = ["confirm", "back", "menu", "context", "previous_section", "next_section", "delete", "shift"].includes(nav);
    const gap = action ? 220 : 80;
    if (nav === lastNav.nav && now - lastNav.at < gap) return;
    lastNav = { nav, at: now };

    // Dentro del teclado virtual, L1/R1 mueven el cursor, cuadrado borra y
    // L2 activa mayúsculas. El resto del mando sigue navegando las teclas.
    if (keyboardOpen) {
      if (nav === "previous_section") {
        keyboardPanel?.moveCursor(-1);
        playSound("move");
        return;
      }
      if (nav === "next_section") {
        keyboardPanel?.moveCursor(1);
        playSound("move");
        return;
      }
      if (nav === "delete") {
        keyboardPanel?.deleteChar();
        return;
      }
      if (nav === "shift") {
        keyboardPanel?.toggleShift();
        return;
      }
    }

    navLog("nav", nav, document.activeElement);
    const before = document.activeElement;
    const navStarted = performance.now();
    const scope = gamepadScope();
    if (!scope) {
      navLog("nav:no-scope", nav);
      return;
    }
    switch (nav) {
      case "up":
      case "down":
      case "left":
      case "right":
        if (navigateMenu(nav)) break;
        if (cfg?.console_mode && navigateConsole(nav)) break;
        navigate(nav, scope, view);
        break;
      case "confirm": {
        const active =
          document.activeElement instanceof Element && document.activeElement.closest(".dropdown-menu")
            ? document.activeElement
            : currentFocus(scope);
        if (!active) {
          focusInitial(scope, view);
          break;
        }
        playSound("confirm");
        if (isTextField(active)) {
          openVirtualKeyboard(active);
          break;
        }
        active.click();
        refocusSoon();
        break;
      }
      case "back": {
        playSound("back");
        if (document.querySelector(".gallery")) {
          document.querySelector(".gallery-backdrop")?.click();
          refocusSoon();
          break;
        }
        if (lastVisible(".dropdown-menu")) {
          window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
          refocusSoon();
          break;
        }
        const modal = lastVisible(".modal-backdrop");
        if (modal) {
          modal.click();
          refocusSoon();
          break;
        }
        if (consoleSearchOpen) {
          closeConsoleSearch();
          break;
        }
        const menu = lastVisible(".context-menu");
        if (menu) {
          if (contextMenu?.console && contextMenu.submenu) {
            const key = contextMenu.submenu;
            const parent = menu.querySelector(`.ctx-group[data-ctx-group="${key}"] .ctx-parent`);
            contextMenu = { ...contextMenu, submenu: null };
            if (parent) focusElement(parent);
            break;
          }
          const card = contextMenu?.game?.id;
          document.querySelector(".ctx-scrim")?.click();
          focusCard(card);
          break;
        }
        if (consoleGalleryOpen) {
          closeConsoleGallery(true);
          break;
        }
        if (adjusting) {
          cancelAdjust();
          refocusSoon();
          break;
        }
        if (view !== "library") {
          view = "library";
          showBackdrop(null);
          refocusSoon();
        }
        break;
      }
      case "menu": {
        if (adjusting) cancelAdjust();
        contextMenu = null;
        pendingDelete = null;
        const openingSettings = view !== "settings";
        playSound(openingSettings ? "confirm" : "back");
        if (openingSettings) resetConsoleSearch();
        view = openingSettings ? "settings" : "library";
        showBackdrop(null);
        if (openingSettings && cfg?.console_mode) focusSettingsCategorySoon();
        else refocusSoon();
        break;
      }
      case "delete":
      case "context": {
        const active = currentFocus(scope);
        if (
          cfg?.console_mode
          && active
          && active.matches(".context-menu .ctx-parent")
        ) {
          const key = active.closest(".ctx-group")?.dataset.ctxGroup;
          if (key) {
            playSound("confirm");
            toggleContextSubmenu(key);
            break;
          }
        }
        if (nav !== "context") break;
        if (!active?.matches("[data-gamepad-context='true']")) break;
        playSound("confirm");
        const rect = active.getBoundingClientRect();
        active.dispatchEvent(new MouseEvent("contextmenu", {
          bubbles: true,
          cancelable: true,
          clientX: rect.left + rect.width / 2,
          clientY: rect.top + rect.height / 2,
        }));
        refocusSoon();
        break;
      }
      case "previous_section":
      case "shift": {
        if (cfg?.console_mode && view === "settings" && scope === document.querySelector(".shell") && stepSettingsTab(-1)) break;
        if (stepConsoleCard(-1)) break;
        if (scope !== document.querySelector(".shell")) break;
        const rail = document.querySelector(".rail");
        const first = rail ? focusables(rail)[0] : null;
        if (first) focusElement(first);
        break;
      }
      case "next_section": {
        if (cfg?.console_mode && view === "settings" && scope === document.querySelector(".shell") && stepSettingsTab(1)) break;
        if (stepConsoleCard(1)) break;
        if (scope !== document.querySelector(".shell")) break;
        const content = document.querySelector(".content");
        const first = content ? focusables(content)[0] : null;
        if (first) focusElement(first);
        break;
      }
    }
    if (
      document.activeElement !== before
      && ["up", "down", "left", "right", "previous_section", "next_section", "shift"].includes(nav)
    ) {
      playSound("move");
    }
    navLog("nav:done", `${nav} ${(performance.now() - navStarted).toFixed(1)}ms`, document.activeElement);
    navLogNow();
  }

  function handleScanResult(result) {
    const next = Array.isArray(result) ? result : result?.games;
    if (Array.isArray(next)) applyLibrary(next);
    const ignored = Array.isArray(result?.ignored) ? result.ignored : [];
    if (ignored.length) ignoredScan = { items: ignored, adding: "" };
  }
  async function scan() {
    try {
      handleScanResult(await invoke("scan"));
    } catch (e) {
      pushToast(String(e));
    }
  }
  async function scanEmulation() {
    try {
      handleScanResult(await invoke("scan_emulation"));
    } catch (e) {
      pushToast(String(e));
    }
  }
  function closeIgnoredScan() {
    if (ignoredScan?.adding) return;
    ignoredScan = null;
  }
  async function addIgnoredExecutable(item) {
    if (!ignoredScan || ignoredScan.adding) return;
    const current = ignoredScan;
    ignoredScan = { ...current, adding: item.executable };
    try {
      const added = await invoke("add_manual_game", {
        title: item.title,
        executable: item.executable,
        installDir: item.install_dir || null,
        platform: null,
      });
      const items = current.items.filter((entry) => entry.executable !== item.executable);
      ignoredScan = items.length ? { items, adding: "" } : null;
      pushToast($t("ignoredScan.added", { values: { name: added.title } }));
    } catch (e) {
      ignoredScan = { ...current, adding: "" };
      pushToast(String(e));
    }
  }
  async function fetchArt() {
    await invoke("fetch_art", { only: null });
  }
  async function fetchTiers() {
    await invoke("fetch_tiers");
  }

  async function startContextGame() {
    const game = contextMenu.game;
    contextMenu = null;
    await playGame(game);
  }

  function positionContextMenu(node, menu) {
    if (menu.console) return;
    const place = () => {
      const pad = 8;
      const width = node.offsetWidth || 180;
      const height = node.offsetHeight || 0;
      const vw = window.innerWidth;
      const vh = window.innerHeight;
      let left = menu.x;
      if (left + width + pad > vw) left = menu.x - width;
      left = Math.min(Math.max(left, pad), Math.max(pad, vw - width - pad));
      let top = menu.y;
      if (top + height + pad > vh) top = menu.y - height;
      top = Math.min(Math.max(top, pad), Math.max(pad, vh - height - pad));
      const submenuWidth = 195;
      const flip = left - submenuWidth - pad >= 0
        && left + width + submenuWidth + pad > vw;
      node.style.left = `${Math.round(left)}px`;
      node.style.top = `${Math.round(top)}px`;
      node.classList.toggle("flip", flip);
    };
    place();
    window.addEventListener("resize", place);
    return {
      update(next) {
        menu = next;
        place();
      },
      destroy() {
        window.removeEventListener("resize", place);
      },
    };
  }

  function placeSubmenu(group) {
    const submenu = group.querySelector(".ctx-submenu");
    if (!submenu) return;
    submenu.classList.remove("up");
    const rect = submenu.getBoundingClientRect();
    const pad = 8;
    if (rect.bottom > window.innerHeight - pad) {
      const groupRect = group.getBoundingClientRect();
      if (groupRect.bottom - rect.height >= pad) {
        submenu.classList.add("up");
      }
    }
  }

  function toggleContextSubmenu(key) {
    if (!contextMenu?.console || !key) return;
    contextMenu = {
      ...contextMenu,
      submenu: contextMenu.submenu === key ? null : key,
    };
  }

  function leaveContextGroup(event, key) {
    if (!contextMenu?.console || contextMenu.submenu !== key) return;
    const next = event.relatedTarget;
    if (next instanceof Node && event.currentTarget.contains(next)) return;
    contextMenu = { ...contextMenu, submenu: null };
  }

  function openContext(e, game) {
    // En consola el menú es un panel fijo a la izquierda, no un emergente.
    const onConsole = Boolean(cfg?.console_mode);
    if (onConsole) consoleGalleryOpen = false;
    contextConsole = onConsole;
    contextMenu = {
      game,
      x: onConsole ? 0 : e.clientX,
      y: onConsole ? 0 : e.clientY,
      console: onConsole,
      submenu: null,
    };
  }

  async function addToFolder(folderId) {
    const game = contextMenu.game;
    contextMenu = null;
    folders = await invoke("folder_add_game", { id: folderId, gameId: game.id });
  }

  async function removeFromFolder(folderId) {
    const game = contextMenu.game;
    contextMenu = null;
    folders = await invoke("folder_remove_game", { id: folderId, gameId: game.id });
  }

  async function createFolder() {
    const name = folderModal.name.trim();
    const gameId = folderModal.gameId;
    if (!name) return;
    folderModal = null;
    try {
      const folder = await invoke("create_folder", { name });
      if (gameId) await invoke("folder_add_game", { id: folder.id, gameId });
    } catch (e) {
      pushToast(String(e));
    }
  }

  async function deleteFolder() {
    const folder = pendingFolderDelete;
    pendingFolderDelete = null;
    folders = await invoke("remove_folder", { id: folder.id });
    if (activeFolder === folder.id) activeFolder = null;
  }

  function openGameOptions(tab = null) {
    const game = contextMenu.game;
    contextMenu = null;
    if (cfg?.console_mode) {
      consoleOptions = game;
      consoleOptionsTab = tab;
      consoleOptionsOpen = true;
      return;
    }
    selectedId = game.id;
    view = "detail";
    detailOptionsTab = tab;
    detailOptions = true;
  }

  function openLastSession() {
    if (!lastSession) return;
    selectedId = lastSession.id;
    detailOptions = false;
    view = "detail";
  }

  async function createContextShortcut() {
    const game = contextMenu.game;
    contextMenu = null;
    await invoke("create_shortcut", { id: game.id });
  }

  async function stopContextGame() {
    const id = contextMenu.game.id;
    contextMenu = null;
    try {
      await invoke("stop_game");
    } catch (e) {
      pushToast(String(e));
    }
    if (cfg?.console_mode) focusCard(id);
  }

  async function refreshBackdrop() {
    const game = contextMenu.game;
    contextMenu = null;
    const url = await invoke("refresh_backdrop", { id: game.id }).catch(() => null);
    if (!url) return;
    const bust = `${url.includes("?") ? "&" : "?"}t=${Date.now()}`;
    bgKey = game.id;
    bgRequest = setBackdrop(`${url}${bust}`, gameView(game));
    await bgRequest;
  }

  async function deleteGame() {
    const game = pendingDelete;
    pendingDelete = null;
    await invoke("remove_game", { id: game.id });
    if (selectedId === game.id) {
      selectedId = null;
      view = "library";
    }
    showBackdrop(null);
  }

  async function toggleFavorite() {
    const game = contextMenu.game;
    contextMenu = null;
    await invoke("toggle_favorite", { id: game.id });
  }
  // El arte de origen del fondo: cambiarlo obliga a regenerarlo.
  function artSource(game) {
    if (!game) return null;
    return JSON.stringify({
      background: game.art?.background ?? null,
      hero: game.art?.hero ?? null,
      cover: game.art?.cover ?? null,
      banner: game.banner_background ?? false,
      rawg: game.rawg_id ?? null,
      rev: game.art_rev ?? 0,
    });
  }

  // La biblioteca puede llegar por el evento `library` o por `bootstrap`; en
  // ambos casos el arte del juego visible se refresca en caliente.
  function applyLibrary(next) {
    const activeId = view === "detail" ? selectedId : bgKey;
    const before = artSource(games.find((g) => g.id === activeId));
    games = next;
    const savedAccents = {};
    for (const g of next) {
      if (g.accent && !accentMap[g.id]) savedAccents[g.id] = g.accent;
    }
    if (Object.keys(savedAccents).length) accentMap = { ...accentMap, ...savedAccents };
    const after = artSource(next.find((g) => g.id === activeId));
    if (!activeId || after === before) return;
    const { [activeId]: _old, ...rest } = accentMap;
    accentMap = rest;
    bgKey = null;
    showBackdrop(activeId, true);
  }

  async function playGame(game) {
    if (running || game.blocked) return;
    try {
      await invoke("play", { id: game.id });
    } catch (e) {
      pushToast(String(e));
    }
    onChanged();
  }

  async function onChanged() {
    const b = await invoke("bootstrap");
    running = b.running ?? null;
    minecraft = b.minecraft ?? null;
    if (b.cloud) cloud = b.cloud;
    applyLibrary(b.games);
  }

  function withViewPrefs(p) {
    if (!p) return p;
    return p.source === "manual" || p.source === "desktop" ? { ...p, source: "folders" } : p;
  }

  async function refreshCloudData() {
    const b = await invoke("bootstrap");
    cfg = b.cfg ?? cfg;
    cloud = b.cloud ?? cloud;
    prefs = withViewPrefs(b.prefs ?? prefs);
    folders = b.folders ?? [];
    running = b.running ?? null;
    applyLibrary(b.games);
  }

  function toggleProfile() {
    if (view === "profile") {
      view = "library";
      showBackdrop(null);
      return;
    }
    view = "profile";
    showBackdrop(null);
    invoke("cloud_status").then((status) => { if (status) cloud = status; }).catch(() => {});
  }

  const seenAuthUrls = new Set();

  async function handleAuthUrl(url) {
    if (!url || !url.startsWith("auera://auth/callback") || seenAuthUrls.has(url)) return;
    seenAuthUrls.add(url);
    try {
      const outcome = await invoke("cloud_complete_auth", { url });
      if (outcome?.status) cloud = outcome.status;
      view = "profile";
      showBackdrop(null);
      await refreshCloudData().catch(() => {});
      if (outcome?.error) pushToast(outcome.error);
      else if (outcome?.confirmed) pushToast($t("profile.emailConfirmed"));
    } catch (error) {
      pushToast(String(error));
    }
  }

  function openProfileGame(game) {
    if (cfg?.console_mode) return;
    selectedId = game.id;
    detailOptions = false;
    view = "detail";
  }

  function clearFilters() {
    activeFolder = null;
    applyPrefs({ ...prefs, source: null, platform: null, favorites_only: false });
  }

  async function applyPrefs(p) {
    prefs = p;
    await invoke("set_prefs", { prefs: p });
  }

  function reorderLibrary(dragId, targetId, after) {
    const manual = prefs.sort === "manual" && (prefs.library_order?.length ?? 0) > 0;
    let base;
    if (manual) {
      base = orderByIds(games, prefs.library_order).map((g) => g.id);
    } else {
      const visibleIds = new Set(visibleGames.map((g) => g.id));
      const sortedAll = sortGames(games, {
        ...prefs,
        source: null,
        platform: null,
        favorites_only: false,
      });
      base = [
        ...visibleGames.map((g) => g.id),
        ...sortedAll.filter((g) => !visibleIds.has(g.id)).map((g) => g.id),
      ];
    }
    const next = moveRelative(base, dragId, targetId, after);
    if (next === base) return;
    applyPrefs({ ...prefs, sort: "manual", library_order: next });
  }

  function reorderRail(dragId, targetId, after) {
    const saved = (prefs.rail_order?.length ?? 0) > 0;
    let base;
    if (saved) {
      base = orderByIds(favoritePool, prefs.rail_order).map((g) => g.id);
    } else {
      const shown = favoriteGames.map((g) => g.id);
      const shownIds = new Set(shown);
      base = [
        ...shown,
        ...favoritePool.filter((g) => !shownIds.has(g.id)).map((g) => g.id),
      ];
    }
    const next = moveRelative(base, dragId, targetId, after);
    if (next === base) return;
    applyPrefs({ ...prefs, rail_order: next });
  }
  async function applyCfg(c) {
    cfg = c;
    locale.set(c.lang);
    await invoke("set_config", { cfg: c });
  }

  function applyConsoleMode(on) {
    if (consoleApplied === on) return consoleFullscreen;
    consoleApplied = on;
    consoleFullscreen = appWindow.setFullscreen(on).catch(() => {});
    return consoleFullscreen;
  }

  async function enterConsole() {
    resetConsoleSearch();
    consoleBlackout = true;
    consoleSplash = false;
    clearTimeout(consoleSplashTimer);
    consoleSplashTimer = 0;

    // Deja pintar el negro antes de tocar el modo ventana/fullscreen.
    await tick();
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));

    view = "library";
    consoleTab = "library";
    consoleGalleryOpen = false;
    query = "";
    activeFolder = null;
    showBackdrop(null);

    try {
      await applyCfg({ ...cfg, console_mode: true });
      await focusFirstConsoleCard();
      await applyConsoleMode(true);
    } finally {
      // El splash ya es opaco de fondo: se puede retirar el negro debajo.
      consoleSplash = true;
      await tick();
      clearTimeout(consoleSplashTimer);
      consoleSplashTimer = setTimeout(() => {
        consoleSplash = false;
        consoleSplashTimer = 0;
      }, 1050);
      consoleBlackout = false;
    }
  }

  function toggleConsole() {
    if (!cfg) return;
    if (!cfg.console_mode) {
      enterConsole();
      return;
    }
    resetConsoleSearch();
    consoleBlackout = false;
    consoleSplash = false;
    consoleGalleryOpen = false;
    clearTimeout(consoleSplashTimer);
    consoleSplashTimer = 0;
    applyCfg({ ...cfg, console_mode: false });
  }

  async function openSystemMenu() {
    if (!cfg?.console_mode || systemMenuOpen) return;
    systemMenuOpen = true;
    await tick();
    const first = document.querySelector(".system-menu-actions button");
    if (first) focusElement(first);
  }

  function closeSystemMenu() {
    if (!systemMenuOpen) return;
    systemMenuOpen = false;
    refocusSoon();
  }

  function handleHomeButton() {
    const now = performance.now();
    const double = now - lastHomeAt <= HOME_DOUBLE_MS;
    lastHomeAt = now;
    const focused = document.hasFocus();
    navLog("home", `focus=${focused} double=${double} console=${Boolean(cfg?.console_mode)}`);

    if (!focused) {
      invoke("show_launcher").catch(() => {});
      if (double && !cfg?.console_mode) enterConsole();
      return;
    }

    if (cfg?.console_mode) {
      // El segundo toque de un doble pulsado no cierra el menú recién abierto.
      if (double) return;
      if (systemMenuOpen) closeSystemMenu();
      else openSystemMenu();
      return;
    }

    if (double) enterConsole();
  }

  function exitConsoleFromMenu() {
    systemMenuOpen = false;
    toggleConsole();
  }

  function quitLauncher() {
    systemMenuOpen = false;
    invoke("quit_launcher").catch((error) => pushToast(String(error)));
  }

  async function systemPower(action) {
    systemMenuOpen = false;
    try {
      await invoke("system_power", { action });
    } catch (error) {
      pushToast(String(error));
    }
  }

  function selectConsoleTab(tab) {
    consoleGalleryOpen = false;
    resetConsoleSearch();
    if (tab === "settings") {
      view = "settings";
      showBackdrop(null);
      return;
    }
    view = "library";
    consoleTab = tab;
    const first = (tab === "favorites" ? consoleGames.filter((g) => g.favorite) : consoleGames)[0];
    if (first) {
      consoleId = first.id;
      hoverBackdrop(first.id);
    }
  }

  
</script>

<svelte:window
  onkeydown={(e) => {
    if (adjusting && e.key === "Escape") cancelAdjust();
    if (systemMenuOpen && e.key === "Escape") closeSystemMenu();
    if (e.key === "F11") {
      e.preventDefault();
      toggleConsole();
    }
  }}
  onclick={closeConsoleGalleryOutside}
  onresize={() => (viewport = { w: window.innerWidth, h: window.innerHeight })}
/>

<div
  class="shell"
  class:adjusting
  class:console={cfg?.console_mode}
  class:square-corners={cfg?.window_corners === "square"}
  class:wm-corners={cfg?.window_corners === "wm"}
>
  {#if cfg?.light_rays}
    {#if cfg.background_effect === "aurora"}
      <Aurora paused={backgroundPaused} colorStops={auroraStops} fps={effectFps} />
    {:else if cfg.background_effect === "ghost_fibers"}
      <GhostFibers paused={backgroundPaused} glowColor={ghostColor} fps={effectFps} />
    {:else if cfg.background_effect === "heatwave"}
      <Heatwave paused={backgroundPaused} colors={effectPalette} fps={effectFps} />
    {:else if cfg.background_effect === "prism"}
      <Prism paused={backgroundPaused} colors={effectPalette} fps={effectFps} />
    {:else if cfg.background_effect === "faulty_terminal"}
      <FaultyTerminal paused={backgroundPaused} tint={terminalTint} fps={effectFps} />
    {:else if cfg.background_effect === "grainient"}
      <Grainient paused={backgroundPaused} colors={effectPalette} fps={effectFps} />
    {:else if cfg.background_effect !== "grid_distortion"}
      <LightRays paused={backgroundPaused} color={raysColor} fps={effectFps} />
    {/if}
  {/if}
  {#if bgUrls[0]}
    <div class="backdrop" class:visible={bgActive === 0}>
      <img class="backdrop-image" src={bgUrls[0]} alt="" style={style0} />
    </div>
  {/if}
  {#if bgUrls[1]}
    <div class="backdrop" class:visible={bgActive === 1}>
      <img class="backdrop-image" src={bgUrls[1]} alt="" style={style1} />
    </div>
  {/if}
  {#if cfg?.light_rays && cfg.background_effect === "grid_distortion" && !adjusting && bgActive >= 0 && bgUrls[bgActive]}
    <GridDistortion imageSrc={bgUrls[bgActive]} view={bgViews[bgActive]} paused={gameBackgroundPaused} fps={effectFps} />
  {/if}
  <div class="backdrop-dim" class:visible={bgActive >= 0}></div>

  <Titlebar
    {hyprland}
    {query}
    onQuery={(q) => (query = q)}
    {prefs}
    onPrefsChange={(p) => applyPrefs(p)}
    back={view === "detail" || view === "profile"}
    onBack={() => { view = "library"; showBackdrop(null); }}
    settings={view === "settings"}
    onSettings={() => { view = "settings"; }}
    profile={view === "profile"}
    onProfile={toggleProfile}
    account={cloud}
    console={Boolean(cfg?.console_mode)}
    onConsole={toggleConsole}
    consoleTab={view === "settings" ? "settings" : consoleTab}
    onConsoleTab={selectConsoleTab}
    {systemBattery}
    {gamepadInfo}
    running={runningInfo}
    {lastSession}
    {mediaBase}
    onOpenRunning={() => {
      if (!running) return;
      selectedId = running.id;
      detailOptions = false;
      view = "detail";
    }}
    onOpenLastSession={openLastSession}
    {folders}
    {activeFolder}
    onOpenFolder={(id) => (activeFolder = id)}
    onCreateFolder={() => (folderModal = { name: "", gameId: null })}
    onDeleteFolder={(folder) => { if (folder) pendingFolderDelete = folder; }}
  />
  {#if cfg?.console_mode && consoleSearchOpen && view === "library"}
    <div
      class="console-search"
      data-tauri-drag-region="false"
      in:consoleSearchSlide={{ duration: 180 }}
      out:consoleSearchSlide={{ duration: 150 }}
    >
      <Icon name="search" size={18} />
      <input
        bind:this={consoleSearchInput}
        bind:value={query}
        type="text"
        placeholder={$t("titlebar.searchPlaceholder")}
        aria-label={$t("titlebar.search")}
        onkeydown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            closeConsoleSearch();
          }
        }}
      />
    </div>
  {/if}
  <Rail
    {view}
    {selectedId}
    onNavigate={(v) => { view = v; if (v !== "detail") showBackdrop(null); }}
    favorites={favoriteGames}
    {mediaBase}
    onReorder={reorderRail}
    onOpen={(g) => { selectedId = g.id; detailOptions = false; view = "detail"; }}
    onHover={hoverRail}
    onContext={openContext}
  />

  <div
    class="content"
    class:library-view={view === "library" || view === "settings"}
    class:settings-view={view === "settings" || view === "profile"}
    data-gamepad-action={view !== "library" ? "back" : undefined}
    data-gamepad-label={view !== "library" ? $t("titlebar.back") : undefined}
  >
    {#if fatal}
      <div class="screen" in:fade={{ duration: 180 }} out:fade={{ duration: 120 }}>
        <div class="glass" style="padding:20px;">
          <strong>{$t("app.initError")}</strong>
          <div class="muted" style="margin-top:8px;font-size:13px;">{fatal}</div>
        </div>
      </div>
    {:else if view === "library"}
      <div class="screen library-screen">
        <div
          class="library-body"
          in:fly={{ y: 14, duration: 280, delay: 20 }}
          out:fade={{ duration: 140 }}
        >
          <Library
            games={displayedGames}
            {mediaBase}
            {running}
            accentFor={(g) => accentMap[g.id] ?? DEFAULT_ACCENT}
            onSelect={(g) => {
              if (cfg?.console_mode) {
                consoleId = g.id;
                consoleGalleryOpen = false;
                playGame(g);
                return;
              }
              selectedId = g.id;
              detailOptions = false;
              view = "detail";
            }}
            onHover={(g) => {
              hoverBackdrop(g ? g.id : null);
              if (g && cfg?.console_mode) consoleId = g.id;
            }}
            onContext={openContext}
            {query}
            filtersActive={!cfg?.console_mode && Boolean(prefs.source || prefs.platform || prefs.favorites_only || activeFolder)}
            onClearFilters={clearFilters}
            {folders}
            {activeFolder}
            console={Boolean(cfg?.console_mode)}
            onReorder={reorderLibrary}
          />
        </div>
        {#if cfg?.console_mode && consoleInfoGame}
          <ConsoleInfo
            game={consoleInfoGame}
            {mediaBase}
            linux={os === "linux"}
            gallery={consoleGalleryOpen}
            onGalleryClose={() => closeConsoleGallery(true)}
          />
        {/if}
      </div>
    {:else if view === "detail" && selectedGame}
      {#key selectedGame.id}
        <div class="screen detail-screen">
          <Detail
            game={selectedGame}
            {mediaBase}
            accent={selectedAccent}
            accentRgb={selectedAccentRgb}
            {protons}
            {running}
            {minecraft}
            linux={os === "linux"}
            onToast={pushToast}
            onMinecraftChanged={(status) => { minecraft = status; }}
            onChanged={onChanged}
            onAdjustBackground={startAdjust}
            optionsStartTab={detailOptionsTab}
            bind:optionsOpen={detailOptions}
          />
        </div>
      {/key}
    {:else if view === "profile"}
      <div class="screen profile-screen">
        <Profile
          {cloud}
          {games}
          {mediaBase}
          {running}
          accentFor={(g) => accentMap[g.id] ?? DEFAULT_ACCENT}
          onSelectGame={openProfileGame}
          onStatus={(status) => (cloud = status)}
          onSynced={refreshCloudData}
          onToast={pushToast}
        />
      </div>
    {:else if view === "settings" && cfg}
      <div class="screen">
        <Settings
          cfg={cfg}
          {log}
          {busy}
          {protons}
          {dataDir}
          {mediaBase}
          {gamepadInfo}
          linux={os === "linux"}
          onScan={scan}
          onScanEmulation={scanEmulation}
          onFetchArt={fetchArt}
          onFetchTiers={fetchTiers}
          onToast={pushToast}
          onLang={(lang) => locale.set(lang)}
          onConfig={(next) => (cfg = next)}
        />
      </div>
    {/if}
  </div>

  {#if adjusting}
    <div
      class="bg-adjust"
      class:dragging={drag !== null}
      role="application"
      aria-label={$t("background.adjust")}
      use:wheelZoom
      onpointerdown={adjustPointerDown}
      onpointermove={adjustPointerMove}
      onpointerup={adjustPointerUp}
      onpointercancel={adjustPointerUp}
    ></div>
    <div class="bg-adjust-bar glass">
      <div class="bg-adjust-title">
        <strong>{$t("background.adjustTitle")}</strong>
        <span>{$t("background.adjustHint")}</span>
      </div>
      <div class="bg-adjust-actions">
        <button class="ghost" onclick={resetAdjust}>{$t("common.reset")}</button>
        <button class="ghost" onclick={cancelAdjust}>{$t("common.cancel")}</button>
        <button class="primary" onclick={saveAdjust}>{$t("common.save")}</button>
      </div>
    </div>
  {/if}

  {#if contextMenu}
    <div
      class="ctx-scrim"
      onclick={() => (contextMenu = null)}
      oncontextmenu={(e) => { e.preventDefault(); contextMenu = null; }}
      data-gamepad-action="back"
      data-gamepad-label={$t("common.close")}
    ></div>
    <div
      class="context-menu"
      style={contextMenu.console ? "" : `top:${contextMenu.y}px;left:${contextMenu.x}px;`}
      in:fly={{ x: contextConsole ? -360 : 0, duration: contextConsole ? 220 : 0, opacity: 1 }}
      out:fly={{ x: contextConsole ? -360 : 0, duration: contextConsole ? 180 : 0, opacity: 1 }}
      use:positionContextMenu={contextMenu}
    >
      {#if cfg?.console_mode}
        <div class="ctx-game-heading">
          {#if contextMenu.game.art?.logo}
            <img
              src={mediaUrl(mediaBase, contextMenu.game.art.logo, 720)}
              alt={contextMenu.game.title}
              class="ctx-game-logo"
            />
          {:else}
            <div class="ctx-title">{contextMenu.game.title}</div>
          {/if}
        </div>
      {/if}
      {#if running?.id !== contextMenu.game.id}
        <button
          disabled={Boolean(running) || contextMenu.game.blocked}
          onclick={startContextGame}
        >
          <Icon name="play" size={15} />
          {$t("context.play")}
        </button>
      {/if}
      <div
        class="ctx-group"
        class:open={contextMenu.console && contextMenu.submenu === "settings"}
        data-ctx-group="settings"
        role="group"
        onmouseenter={(e) => placeSubmenu(e.currentTarget)}
        onfocusin={(e) => placeSubmenu(e.currentTarget)}
        onfocusout={(e) => leaveContextGroup(e, "settings")}
      >
        <button
          class="ctx-parent"
          data-gamepad-context={contextMenu.console ? "true" : undefined}
          onclick={() => openGameOptions()}
        >
          <Icon name="settings" size={15} />
          {$t("context.settings")}
          <span class="ctx-chevron"><Icon name="next" size={13} /></span>
        </button>
        <div class="ctx-submenu glass">
          <button onclick={createContextShortcut}>
            <Icon name="rocket" size={15} />
            {$t("detail.createShortcut")}
          </button>
          <button onclick={() => openGameOptions("art")}>
            <Icon name="image" size={15} />
            {$t("context.customize")}
          </button>
        </div>
      </div>
      {#if running?.id === contextMenu.game.id && !running.launching}
        <button
          class="danger"
          title={$t("detail.closeGameTitle", { values: { name: contextMenu.game.title } })}
          onclick={stopContextGame}
        >
          <Icon name="stop" size={15} />
          {$t("detail.closeGame")}
        </button>
      {/if}
      <button onclick={toggleFavorite}>
        <Icon name="heart" size={15} />
        {contextMenu.game.favorite ? $t("context.removeFavorite") : $t("context.favorite")}
      </button>
      <button onclick={refreshBackdrop}>
        <Icon name="image" size={15} />
        {$t("context.refreshHover")}
      </button>
      {#if !cfg?.console_mode}
        <div
          class="ctx-group"
          class:open={contextMenu.console && contextMenu.submenu === "folders"}
          data-ctx-group="folders"
          role="group"
          onmouseenter={(e) => placeSubmenu(e.currentTarget)}
          onfocusin={(e) => placeSubmenu(e.currentTarget)}
          onfocusout={(e) => leaveContextGroup(e, "folders")}
        >
          <button
            class="ctx-parent"
            data-gamepad-context={contextMenu.console ? "true" : undefined}
          >
            <Icon name="folder" size={15} />
            {$t("folders.addTo")}
            <span class="ctx-chevron"><Icon name="next" size={13} /></span>
          </button>
          <div class="ctx-submenu glass">
            <button onclick={() => { folderModal = { name: "", gameId: contextMenu.game.id }; contextMenu = null; }}>
              <Icon name="plus" size={15} />
              {$t("folders.new")}
            </button>
            <div class="ctx-separator"></div>
            {#each folders as folder (folder.id)}
              <button
                disabled={folder.games.includes(contextMenu.game.id)}
                onclick={() => addToFolder(folder.id)}
              >
                <Icon name="folder" size={15} />
                {folder.name}
                {#if folder.games.includes(contextMenu.game.id)}
                  <span class="ctx-check"><Icon name="check" size={14} /></span>
                {/if}
              </button>
            {:else}
              <div class="ctx-empty">{$t("folders.none")}</div>
            {/each}
          </div>
        </div>
      {/if}
      {#if activeFolder}
        <button onclick={() => removeFromFolder(activeFolder)}>
          <Icon name="folder" size={15} />
          {$t("folders.removeFrom")}
        </button>
      {/if}
      <button class="danger" onclick={() => { pendingDelete = contextMenu.game; contextMenu = null; }}>
        <Icon name="trash" size={15} />
        {$t("common.delete")}
      </button>
    </div>
  {/if}

  {#if systemMenuOpen}
    <div
      class="modal-backdrop"
      transition:modalBackdrop
      role="presentation"
      onclick={(e) => { if (e.target === e.currentTarget) closeSystemMenu(); }}
      onkeydown={(e) => { if (e.key === "Escape") closeSystemMenu(); }}
      data-gamepad-action="back"
      data-gamepad-label={$t("common.close")}
    >
      <div
        class="modal glass system-menu"
        in:modalPanelIn out:modalPanelOut
        role="dialog"
        aria-modal="true"
        aria-label={$t("systemMenu.title")}
        tabindex="-1"
      >
        <h3>{$t("systemMenu.title")}</h3>
        <div class="system-menu-actions">
          <button type="button" onclick={exitConsoleFromMenu}>
            <Icon name="tv" size={30} />
            <span>{$t("systemMenu.exitConsole")}</span>
          </button>
          <button type="button" onclick={quitLauncher}>
            <Icon name="logout" size={30} />
            <span>{$t("systemMenu.quit")}</span>
          </button>
          <button type="button" onclick={() => systemPower("suspend")}>
            <Icon name="suspend" size={30} />
            <span>{$t("systemMenu.suspend")}</span>
          </button>
          <button type="button" onclick={() => systemPower("reboot")}>
            <Icon name="restart" size={30} />
            <span>{$t("systemMenu.reboot")}</span>
          </button>
          <button type="button" class="danger" onclick={() => systemPower("shutdown")}>
            <Icon name="power" size={30} />
            <span>{$t("systemMenu.shutdown")}</span>
          </button>
        </div>
      </div>
    </div>
  {/if}

  {#if folderModal}
    <div class="modal-backdrop" onclick={() => (folderModal = null)} data-gamepad-action="back" data-gamepad-label={$t("common.close")} transition:modalBackdrop>
      <div class="modal glass" onclick={(e) => e.stopPropagation()} in:modalPanelIn out:modalPanelOut>
        <h3 style="margin-top:0;">{$t("folders.newTitle")}</h3>
        <input
          class="folder-input"
          bind:value={folderModal.name}
          placeholder={$t("folders.namePlaceholder")}
          onkeydown={(e) => e.key === "Enter" && createFolder()}
        />
        <div style="display:flex;justify-content:flex-end;gap:8px;margin-top:16px;">
          <button class="ghost" onclick={() => (folderModal = null)}>{$t("common.cancel")}</button>
          <button class="primary" disabled={!folderModal.name.trim()} onclick={createFolder}>{$t("folders.create")}</button>
        </div>
      </div>
    </div>
  {/if}

  {#if pendingFolderDelete}
    <div class="modal-backdrop" onclick={() => (pendingFolderDelete = null)} data-gamepad-action="back" data-gamepad-label={$t("common.close")} transition:modalBackdrop>
      <div class="modal glass" onclick={(e) => e.stopPropagation()} in:modalPanelIn out:modalPanelOut>
        <h3 style="margin-top:0;">{$t("folders.deleteTitle")}</h3>
        <div style="font-size:13px;opacity:.8;">
          {$t("folders.deleteBody", { values: { name: pendingFolderDelete.name } })}
        </div>
        <div style="display:flex;justify-content:flex-end;gap:8px;margin-top:16px;">
          <button class="ghost" onclick={() => (pendingFolderDelete = null)}>{$t("common.cancel")}</button>
          <button class="danger2" onclick={deleteFolder}>{$t("common.delete")}</button>
        </div>
      </div>
    </div>
  {/if}

  <IgnoredScanDialog
    open={Boolean(ignoredScan)}
    items={ignoredScan?.items ?? []}
    adding={ignoredScan?.adding ?? ""}
    onAdd={addIgnoredExecutable}
    onClose={closeIgnoredScan}
  />

  {#if pendingDelete}
    <div class="modal-backdrop" onclick={() => (pendingDelete = null)} data-gamepad-action="back" data-gamepad-label={$t("common.close")} transition:modalBackdrop>
      <div class="modal glass" onclick={(e) => e.stopPropagation()} in:modalPanelIn out:modalPanelOut>
        <h3 style="margin-top:0;">{$t("deleteModal.title")}</h3>
        <div style="font-size:13px;opacity:.8;">
          {$t("deleteModal.body", { values: { name: pendingDelete.title } })}
        </div>
        <div style="display:flex;justify-content:flex-end;gap:8px;margin-top:16px;">
          <button class="ghost" onclick={() => (pendingDelete = null)}>{$t("common.cancel")}</button>
          <button class="danger2" onclick={deleteGame}>{$t("common.delete")}</button>
        </div>
      </div>
    </div>
  {/if}

  {#if cfg?.console_mode}
    <VirtualKeyboard
      bind:this={keyboardPanel}
      open={keyboardOpen}
      value={keyboardValue}
      caret={keyboardCaret}
      family={gamepadInfo?.family ?? "generic"}
      onInput={typeVirtualKeyboard}
      onClose={closeKeyboard}
    />
  {/if}

  {#if cfg?.console_mode && consoleOptions}
    <GameOptions
      game={consoleOptions}
      bind:opened={consoleOptionsOpen}
      {mediaBase}
      {protons}
      linux={os === "linux"}
      {minecraft}
      onMinecraftChanged={(status) => { minecraft = status; }}
      onToast={pushToast}
      onChanged={onChanged}
      onAdjustBackground={startAdjust}
      startTab={consoleOptionsTab}
    />
  {/if}

  {#if cfg?.console_mode}
    <GamepadHints info={gamepadInfo} items={gamepadHints} detail={view === "detail"} />
  {/if}
  <Toasts {toasts} />
  {#if consoleBlackout}
    <div class="console-blackout"></div>
  {/if}
  {#if consoleSplash}
    <div class="console-splash">
      <img src={appIcon} alt="" />
    </div>
  {/if}
</div>

