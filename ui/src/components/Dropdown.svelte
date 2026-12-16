<script>
  import { tick } from "svelte";
  import { fade, fly } from "svelte/transition";
  import Icon from "./Icon.svelte";
  import Spinner from "./Spinner.svelte";
  import { focusElement } from "../lib/gamepad";

  export let value;
  export let options = [];
  export let onChange = () => {};
  export let prefix = "";
  // Acciones sueltas bajo el separador, como marcar solo favoritos.
  export let extras = [];
  export let searchable = false;
  export let searchPlaceholder = "";
  export let filters = [];
  export let activeFilter = null;
  export let onFilterChange = () => {};
  export let emptyLabel = "";
  export let disabled = false;
  export let busy = false;

  const MENU_WIDTH = 170;
  const FILTER_MENU_WIDTH = 220;
  const MAX_VISIBLE = 200;

  let open = false;
  let toggle;
  let anchor = { top: 0, left: 0 };
  let sub = null;
  let query = "";
  let searchInput;

  $: current =
    options.find((opt) => opt.value === value)?.label ??
    options
      .flatMap((opt) => opt.children ?? [])
      .find((entry) => entry.value === value)?.label ??
    "";

  $: visibleOptions = (() => {
    if (!searchable) return options;
    const needle = query.trim().toLowerCase();
    const list = needle
      ? options.filter((opt) => !opt.divider
          && `${opt.label ?? ""} ${opt.value ?? ""}`.toLowerCase().includes(needle))
      : options;
    return list.slice(0, MAX_VISIBLE);
  })();

  $: menuWidth = filters.length ? FILTER_MENU_WIDTH : MENU_WIDTH;

  // El menú va en coordenadas de ventana para que el scroll de la lista no lo recorte.
  function show() {
    if (disabled || busy) return;
    const rect = toggle.getBoundingClientRect();
    const left = Math.max(12, Math.min(rect.left, window.innerWidth - menuWidth - 12));
    anchor = { top: rect.bottom + 6, left };
    sub = null;
    query = "";
    open = true;
    if (searchable) tick().then(() => searchInput?.focus());
  }

  function close() {
    const fromMenu = toggle?.isConnected
      && document.activeElement instanceof Element
      && Boolean(document.activeElement.closest(".dropdown-menu"));
    open = false;
    sub = null;
    if (fromMenu) focusElement(toggle);
  }

  function run(extra) {
    close();
    extra.onSelect();
  }

  function choose(next) {
    close();
    if (next !== value) onChange(next);
  }

  function changeFilter(next) {
    if (next === activeFilter) return;
    query = "";
    onFilterChange(next);
    if (searchable) tick().then(() => searchInput?.focus());
  }

  function openSub(opt, button) {
    const rect = button.getBoundingClientRect();
    const height = Math.min(320, opt.children.length * 34 + 24);
    // Si no cabe a la derecha, el submenú se abre pegado al lado izquierdo del menú.
    const right = rect.right + 6;
    const left = right + MENU_WIDTH <= window.innerWidth - 12
      ? right
      : Math.max(12, anchor.left - MENU_WIDTH - 6);
    sub = {
      entries: opt.children,
      opener: opt.value,
      top: Math.max(12, Math.min(rect.top, window.innerHeight - height - 12)),
      left,
    };
  }

  // El gamepad vuelve con «atrás»; primero cierra el submenú, luego el menú.
  function onKeydown(event) {
    if (event.key !== "Escape" || !open) return;
    event.preventDefault();
    if (sub) sub = null;
    else close();
  }

  function activate(opt, event) {
    if (!opt.children) {
      choose(opt.value);
      return;
    }
    if (opt.value !== value) onChange(opt.value);
    openSub(opt, event.currentTarget);
  }

  function runEntry(entry) {
    if (entry.onSelect) run(entry);
    else choose(entry.value);
  }

  // El menú vive en <body> para que ningún `backdrop-filter` ancestro lo
  // convierta en un bloque contenedor de `position: fixed`.
  function portal(node) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="dropdown" class:open>
  <button
    bind:this={toggle}
    class="dropdown-toggle"
    class:busy
    disabled={disabled || busy}
    aria-busy={busy}
    onclick={() => (open ? close() : show())}
  >
    {#if prefix}<span class="dropdown-prefix">{prefix}</span>{/if}
    <span>{current}</span>
    {#if busy}<Spinner size={12} />{:else}<Icon name="chevron" size={12} />{/if}
  </button>
  {#if open}
    <div use:portal class="dropdown-scrim" onclick={close} transition:fade={{ duration: 110 }}></div>
    <div
      use:portal
      class="dropdown-menu glass"
      style={`top:${anchor.top}px;left:${anchor.left}px;${filters.length ? `width:${FILTER_MENU_WIDTH}px;` : ""}`}
      transition:fly={{ y: -6, duration: 150 }}
    >
      {#if filters.length}
        <div class="dropdown-filters" role="group">
          {#each filters as entry (entry.value)}
            <button
              class:active={entry.value === activeFilter}
              aria-pressed={entry.value === activeFilter}
              onclick={() => changeFilter(entry.value)}
            >
              {entry.label}
            </button>
          {/each}
        </div>
      {/if}
      {#if searchable}
        <input
          bind:this={searchInput}
          class="dropdown-search"
          bind:value={query}
          placeholder={searchPlaceholder}
          spellcheck="false"
          onkeydown={(event) => {
            if (event.key === "Enter" && visibleOptions.length) {
              event.preventDefault();
              const first = visibleOptions.find((option) => !option.divider);
              if (first) choose(first.value);
            }
          }}
        />
      {/if}
      {#each visibleOptions as opt, index (opt.value ?? `divider-${index}`)}
        {#if opt.divider}
          <div class="dropdown-divider"></div>
        {:else}
          <button
            class="dropdown-option"
            data-option={opt.value}
            class:active={opt.value === value}
            onclick={(e) => activate(opt, e)}
            onmouseenter={(e) => opt.children && openSub(opt, e.currentTarget)}
          >
            <span>{opt.label}</span>
            {#if opt.children}<Icon name="next" size={12} />{/if}
          </button>
        {/if}
      {/each}
      {#if !visibleOptions.length && emptyLabel}
        <p class="dropdown-empty">{emptyLabel}</p>
      {/if}
      {#if extras.length}
        <div class="dropdown-divider"></div>
        {#each extras as extra}
          <button class="dropdown-extra" class:active={extra.active} class:danger={extra.danger} onclick={() => run(extra)}>
            <Icon name={extra.icon ?? "check"} size={12} />
            <span>{extra.label}</span>
          </button>
        {/each}
      {/if}
    </div>
    {#if sub}
      <div
        use:portal
        class="dropdown-menu glass dropdown-sub"
        data-opener={sub.opener}
        style={`top:${sub.top}px;left:${sub.left}px;width:${MENU_WIDTH}px;`}
        transition:fly={{ x: 4, duration: 120 }}
      >
        {#each sub.entries as entry, index (entry.value ?? `sub-${index}`)}
          {#if entry.divider}
            <div class="dropdown-divider"></div>
          {:else}
            <button
              class="dropdown-action"
              class:active={entry.value !== undefined && entry.value === value}
              onclick={() => runEntry(entry)}
            >
              {#if entry.icon}<Icon name={entry.icon} size={12} />{/if}
              <span>{entry.label}</span>
            </button>
          {/if}
        {/each}
      </div>
    {/if}
  {/if}
</div>
