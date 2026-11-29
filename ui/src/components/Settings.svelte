<script>
  import { invoke } from "@tauri-apps/api/core";

  export let cfg;
  export let isWindows = false;
  export let log = [];
  export let busy = { scanning: false, art: false, tiers: false, prefix: false };
  export let onScan = () => {};
  export let onFetchArt = () => {};
  export let onFetchTiers = () => {};

  const TABS = [
    { key: "general", label: "General" },
    { key: "library", label: "Biblioteca" },
    { key: "integrations", label: "Integraciones" },
    { key: "advanced", label: "Avanzado" },
  ];

  let tab = "general";

  async function save() {
    await invoke("set_config", { cfg });
  }

  async function addFolder() {
    const path = prompt("Ruta de carpeta:");
    if (!path) return;
    cfg.watched_folders = [...cfg.watched_folders, path];
    await save();
  }
</script>

<div class="settings">
  <nav class="side-nav">
    {#each TABS as entry (entry.key)}
      <button class:active={tab === entry.key} onclick={() => (tab = entry.key)}>{entry.label}</button>
    {/each}
  </nav>

  <div class="side-pane scroll">
    <div class="glass settings-card">
      {#if tab === "general"}
        <section class="side-section">
          <h4>Entrada</h4>
          <label class="check-row">
            <input type="checkbox" bind:checked={cfg.gamepad_enabled} onchange={save} />
            Mando (gamepad)
          </label>
          <p class="side-hint">Navegación con mando en la biblioteca y el rail de favoritos.</p>
        </section>

        <section class="side-section">
          <h4>Ventana</h4>
          <p class="side-hint">
            Tamaño recordado: {Math.round(cfg.window_size[0])} × {Math.round(cfg.window_size[1])} px.
          </p>
        </section>
      {:else if tab === "library"}
        <section class="side-section">
          <h4>Launchers</h4>
          <label class="check-row"><input type="checkbox" bind:checked={cfg.scan_steam} onchange={save} /> Steam</label>
          <label class="check-row"><input type="checkbox" bind:checked={cfg.scan_epic} onchange={save} /> Epic</label>
          <label class="check-row"><input type="checkbox" bind:checked={cfg.scan_heroic} onchange={save} /> Heroic</label>
          <label class="check-row"><input type="checkbox" bind:checked={cfg.scan_hydra} onchange={save} /> Hydra</label>
          <label class="check-row"><input type="checkbox" bind:checked={cfg.scan_desktop} onchange={save} /> Desktop</label>
          <div class="side-row" style="margin-top:12px;">
            <button class="primary" disabled={busy.scanning} onclick={onScan}>
              {busy.scanning ? "Escaneando…" : "Escanear ahora"}
            </button>
          </div>
        </section>

        <section class="side-section">
          <h4>Carpetas vigiladas</h4>
          {#if cfg.watched_folders.length}
            <ul class="settings-list">
              {#each cfg.watched_folders as folder}
                <li>{folder}</li>
              {/each}
            </ul>
          {:else}
            <p class="side-hint">Sin carpetas extra. Se buscan juegos en las ubicaciones de los launchers.</p>
          {/if}
          <button class="ghost" style="margin-top:8px;" onclick={addFolder}>Añadir carpeta</button>
        </section>
      {:else if tab === "integrations"}
        <section class="side-section">
          <h4>SteamGridDB</h4>
          <input
            class="settings-input"
            bind:value={cfg.steamgrid_key}
            onchange={save}
            placeholder="Clave de API"
          />
          <label class="check-row" style="margin-top:8px;">
            <input type="checkbox" bind:checked={cfg.steamgrid_enabled} onchange={save} />
            Descargar arte automáticamente
          </label>
          <div class="side-row" style="margin-top:8px;">
            <button class="ghost" disabled={busy.art} onclick={onFetchArt}>
              {busy.art ? "Sincronizando…" : "Sincronizar arte"}
            </button>
          </div>
        </section>

        {#if !isWindows}
          <section class="side-section">
            <h4>ProtonDB</h4>
            <label class="check-row">
              <input type="checkbox" bind:checked={cfg.protondb_enabled} onchange={save} />
              Consultar compatibilidad
            </label>
            <div class="side-row" style="margin-top:8px;">
              <button class="ghost" disabled={busy.tiers} onclick={onFetchTiers}>
                {busy.tiers ? "Sincronizando…" : "Sincronizar tiers"}
              </button>
            </div>
          </section>
        {/if}
      {:else}
        <section class="side-section">
          <h4>Registro</h4>
          {#if log.length}
            <div class="settings-log scroll">
              {#each log as line}<div>{line}</div>{/each}
            </div>
          {:else}
            <p class="side-hint">Sin actividad todavía.</p>
          {/if}
        </section>
      {/if}
    </div>
  </div>
</div>
