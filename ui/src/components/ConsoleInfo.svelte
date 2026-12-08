<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { mediaUrl, warmMedia } from "../lib/tauri";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n";

  export let game;
  export let mediaBase = "";
  export let running = null;
  export let linux = false;
  export let onToast = () => {};

  const LOGO_WIDTH = 480;
  const SHOT_WIDTH = 640;
  const TIERS = {
    platinum: "Platinum",
    gold: "Gold",
    silver: "Silver",
    bronze: "Bronze",
    borked: "Borked",
  };

  let logoPath = null;
  let logoUrl = null;
  let shots = [];
  let shotIndex = 0;
  let shotsId = null;
  let stopping = false;

  // Las capturas llegan por tandas; se ignoran las del juego anterior.
  onMount(() => {
    let off = null;
    listen("game-shots", (event) => {
      if (event.payload.id !== game.id) return;
      shots = event.payload.shots ?? [];
      if (shotIndex >= shots.length) shotIndex = Math.max(0, shots.length - 1);
    }).then((stop) => {
      off = stop;
      // El primer evento pudo salir antes de registrar el listener.
      if (game) loadShots(game.id, true);
    });
    return () => off?.();
  });

  $: if (game) loadShots(game.id);
  $: if (game?.art?.logo !== logoPath) loadLogo(game?.art?.logo);
  $: shotSrc = shots[shotIndex] ? mediaUrl(mediaBase, shots[shotIndex], SHOT_WIDTH) : null;
  $: playtime =
    game.playtime_min === 0
      ? "—"
      : game.playtime_min < 60
        ? `${game.playtime_min} min`
        : `${Math.floor(game.playtime_min / 60)} h ${game.playtime_min % 60} min`;
  $: size = game.size_bytes ? `${(game.size_bytes / 1073741824).toFixed(1)} GB` : "—";
  $: isNativeLinux = game.platform === "linux" && !/\.exe$/i.test(game.executable ?? "");
  $: tier = (() => {
    const label = TIERS[game.tier ?? ""];
    if (label) return label;
    if (isNativeLinux) return $t("detail.tierNative");
    return "—";
  })();
  $: isRunning = running?.id === game.id;

  function loadShots(id, force = false) {
    if (!force && id === shotsId) return;
    shotsId = id;
    shots = [];
    shotIndex = 0;
    invoke("game_screenshots", { id }).catch(() => {});
  }

  // El logo entra cuando su miniatura ya está en caché.
  async function loadLogo(path) {
    logoPath = path;
    logoUrl = null;
    if (!path) return;
    await warmMedia(path, LOGO_WIDTH);
    if (logoPath !== path) return;
    logoUrl = mediaUrl(mediaBase, path, LOGO_WIDTH);
  }

  function stepShot(step) {
    if (shots.length < 2) return;
    shotIndex = (shotIndex + step + shots.length) % shots.length;
  }

  async function stopGame() {
    if (stopping) return;
    stopping = true;
    try {
      await invoke("stop_game");
    } catch (e) {
      onToast(String(e));
    } finally {
      stopping = false;
    }
  }
</script>

<div class="console-side">
  <div class="console-head">
    {#if logoUrl}
      <img class="console-logo" src={logoUrl} alt={game.title} />
    {:else}
      <h2 class="console-name">{game.title}</h2>
    {/if}
  </div>

  <div class="console-shot" class:empty={!shotSrc}>
    {#if shotSrc}
      <img src={shotSrc} alt={$t("detail.shotAlt", { values: { name: game.title, current: shotIndex + 1, total: shots.length } })} />
    {/if}
    {#if shots.length > 1}
      <button class="console-shot-arrow prev" aria-label={$t("detail.previousShot")} onclick={() => stepShot(-1)}>
        <Icon name="back" size={16} />
      </button>
      <button class="console-shot-arrow next" aria-label={$t("detail.nextShot")} onclick={() => stepShot(1)}>
        <Icon name="next" size={16} />
      </button>
      <div class="console-shot-dots">
        {#each shots as shot, index (shot)}
          <button
            class="shots-dot"
            class:active={index === shotIndex}
            aria-label={$t("detail.goToShot", { values: { index: index + 1 } })}
            onclick={() => (shotIndex = index)}
          ></button>
        {/each}
      </div>
    {/if}
  </div>

  <div class="console-panel">
    <div class="console-details">
      <div class="console-meta">
        <span>{$t("detail.playtime")} <b>{playtime}</b></span>
        <span>{$t("detail.weight")} <b>{size}</b></span>
        <span>{$t("detail.platform")} <b>{game.platform === "linux" ? "Linux" : "Windows"}</b></span>
        {#if linux}
          <span>{$t("detail.compatibility")} <b>{tier}</b></span>
        {/if}
      </div>

      {#if isRunning && !running.launching}
        <div class="console-actions">
          <button
            class="ghost console-stop"
            aria-label={$t("detail.closeGame")}
            title={$t("detail.closeGameTitle", { values: { name: game.title } })}
            disabled={stopping}
            onclick={stopGame}
          >
            <Icon name="stop" size={16} />
            {$t("detail.closeGame")}
          </button>
        </div>
      {/if}
    </div>
  </div>
</div>
