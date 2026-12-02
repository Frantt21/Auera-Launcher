<script>
  import { tick } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import Dropdown from "./Dropdown.svelte";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n";

  export let query = "";
  export let onQuery = () => {};
  export let prefs = { sort: "recent", source: null, platform: null, favorites_only: false };
  export let onPrefsChange = () => {};
  export let back = false;
  export let onBack = () => {};
  export let settings = false;
  export let onSettings = () => {};

  $: sorts = [
    { value: "recent", label: $t("titlebar.sortRecent") },
    { value: "name", label: $t("titlebar.sortName") },
    { value: "playtime", label: $t("titlebar.sortPlaytime") },
    { value: "size", label: $t("titlebar.sortSize") },
  ];

  $: sources = [
    { value: "", label: $t("titlebar.sourceAll") },
    { value: "steam", label: "Steam" },
    { value: "epic", label: "Epic" },
    { value: "heroic", label: "Heroic" },
    { value: "hydra", label: "Hydra" },
    { value: "desktop", label: "Desktop" },
    { value: "manual", label: $t("titlebar.sourceFolders") },
  ];

  $: platforms = [
    { value: "", label: $t("titlebar.platformAll") },
    { value: "windows", label: "Windows" },
    { value: "linux", label: "Linux" },
  ];

  $: extras = [
    {
      label: $t("titlebar.favoritesOnly"),
      active: prefs.favorites_only,
      onSelect: () => update({ favorites_only: !prefs.favorites_only }),
    },
  ];

  function update(patch) {
    onPrefsChange({ ...prefs, ...patch });
  }

  const appWindow = getCurrentWindow();

  let open = false;
  let inputEl = null;

  function minimize() {
    appWindow.minimize();
  }

  // En Linux `maximizable: false` no llega al gestor de ventanas y el doble
  // clic del arrastre maximiza igual. Bloqueamos solo ese gesto en el fondo.
  function noMaximize(node) {
    function onMouseDown(e) {
      if (e.button !== 0 || e.detail !== 2) return;
      if (!(e.target instanceof HTMLElement)) return;
      if (!e.target.closest('[data-tauri-drag-region="deep"]')) return;
      if (e.target.closest('[data-tauri-drag-region="false"]')) return;
      e.stopPropagation();
      e.preventDefault();
    }
    node.addEventListener("mousedown", onMouseDown, true);
    return {
      destroy() {
        node.removeEventListener("mousedown", onMouseDown, true);
      },
    };
  }

  function close() {
    appWindow.close();
  }

  async function toggleSearch() {
    if (open) {
      open = false;
      onQuery("");
      return;
    }
    open = true;
    await tick();
    inputEl?.focus();
  }
</script>

<div class="titlebar" data-tauri-drag-region="deep" use:noMaximize>
  {#if back}
    <button class="title-back" data-tauri-drag-region="false" onclick={onBack} aria-label={$t("titlebar.back")}>
      <Icon name="back" size={16} />
    </button>
  {/if}

  {#if !back && !settings}
    <div class="title-search" class:open data-tauri-drag-region="false">
      <input
        bind:this={inputEl}
        value={query}
        placeholder={$t("titlebar.searchPlaceholder")}
        oninput={(e) => onQuery(e.currentTarget.value)}
        onkeydown={(e) => { if (e.key === "Escape") toggleSearch(); }}
      />
      <button class="title-search-btn" onclick={toggleSearch} aria-label={open ? $t("titlebar.closeSearch") : $t("titlebar.search")}>
        <Icon name="search" size={14} />
      </button>
      <Dropdown value={prefs.sort} options={sorts} onChange={(sort) => update({ sort })} {extras} />
      <Dropdown
        prefix={$t("titlebar.source")}
        value={prefs.source ?? ""}
        options={sources}
        onChange={(source) => update({ source: source || null })}
      />
      <Dropdown
        prefix={$t("titlebar.platform")}
        value={prefs.platform ?? ""}
        options={platforms}
        onChange={(platform) => update({ platform: platform || null })}
      />
    </div>
  {/if}

  <button
    class="title-settings"
    class:active={settings}
    data-tauri-drag-region="false"
    onclick={onSettings}
    aria-label={$t("titlebar.settings")}
  >
    <Icon name="settings" size={15} />
  </button>

  <div class="window-cluster" data-tauri-drag-region="false">
    <button aria-label={$t("titlebar.minimize")} onclick={minimize}><Icon name="min" size={12} /></button>
    <span class="cluster-divider"></span>
    <button class="danger" aria-label={$t("titlebar.close")} onclick={close}><Icon name="close" size={12} /></button>
  </div>
</div>
