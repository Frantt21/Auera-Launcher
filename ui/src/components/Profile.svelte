<script>
  import { invoke } from "@tauri-apps/api/core";
  import { mediaUrl } from "../lib/tauri";
  import Icon from "./Icon.svelte";
  import GameCard from "./GameCard.svelte";
  import Spinner from "./Spinner.svelte";
  import { t } from "../lib/i18n";

  export let cloud = null;
  export let games = [];
  export let mediaBase = "";
  export let running = null;
  export let accentFor = () => "#e6e6ec";
  export let onSelectGame = () => {};
  export let onStatus = () => {};
  export let onSynced = () => {};
  export let onToast = () => {};

  let mode = "login";
  let email = "";
  let username = "";
  let nickname = "";
  let password = "";
  let passwordConfirm = "";
  let busy = false;
  let syncing = false;
  let error = "";
  let notice = "";

  $: signedIn = Boolean(cloud?.signed_in && cloud?.user);
  $: user = cloud?.user ?? null;
  $: playingNow = user
    ? running
      ? { title: running.title, launching: running.launching }
      : cloud?.playing?.id
        ? { title: cloud.playing.title || cloud.playing.id, launching: false }
        : null
    : null;
  $: initial = (user?.nickname || user?.display_name || user?.username || user?.email || "?")
    .trim()
    .slice(0, 1)
    .toUpperCase();
  $: serverError = cloud?.error ?? "";
  $: shownError = error || serverError;
  $: recentGames = [...games]
    .filter((game) => (game.last_played ?? 0) > 0)
    .sort((a, b) => (b.last_played ?? 0) - (a.last_played ?? 0))
    .slice(0, 8);
  $: totalMinutes = games.reduce((sum, game) => sum + (game.playtime_min ?? 0), 0);
  $: totalHours = `${(Math.round((totalMinutes / 60) * 10) / 10).toLocaleString(undefined, {
    maximumFractionDigits: 1,
  })} h`;
  $: totalGames = games.length;
  $: bannerGame = [...games].sort(
    (a, b) => (b.playtime_min ?? 0) - (a.playtime_min ?? 0)
  )[0] ?? recentGames[0] ?? null;
  $: bannerPath =
    bannerGame?.art?.background ||
    bannerGame?.art?.hero ||
    bannerGame?.art?.cover ||
    null;
  $: bannerUrl = bannerPath ? mediaUrl(mediaBase, bannerPath, 1600) : null;
  $: lastSyncText = cloud?.last_sync_at
    ? new Date(cloud.last_sync_at).toLocaleString(undefined, {
        day: "2-digit",
        month: "short",
        hour: "2-digit",
        minute: "2-digit",
      })
    : $t("profile.neverSynced");

  function validNewPassword(value) {
    return [...value].length >= 8 && /\p{L}/u.test(value) && /[0-9]/.test(value);
  }

  function validUsername(value) {
    return /^[A-Za-z0-9_]{3,24}$/.test(value.trim());
  }

  function validNickname(value) {
    const text = value.trim();
    const length = [...text].length;
    return length >= 2 && length <= 40 && !/[\u0000-\u001f\u007f]/.test(text);
  }

  function switchMode(next) {
    mode = next;
    error = "";
    notice = "";
    password = "";
    passwordConfirm = "";
  }

  async function submit(event) {
    event.preventDefault();
    if (busy) return;
    if (mode === "register") {
      if (!validUsername(username)) {
        error = $t("profile.usernameRule");
        return;
      }
      if (!validNickname(nickname)) {
        error = $t("profile.nicknameRule");
        return;
      }
      if (!validNewPassword(password)) {
        error = $t("profile.passwordRule");
        return;
      }
      if (password !== passwordConfirm) {
        error = $t("profile.passwordMismatch");
        return;
      }
    }
    busy = true;
    error = "";
    notice = "";
    try {
      if (mode === "login") {
        const status = await invoke("cloud_sign_in", { email, password });
        onStatus(status);
        password = "";
        if (status?.signed_in) await onSynced();
      } else {
        const result = await invoke("cloud_sign_up", {
          email,
          password,
          passwordConfirm,
          username: username.trim(),
          nickname: nickname.trim(),
        });
        onStatus(result.status);
        password = "";
        passwordConfirm = "";
        if (result.needs_confirmation) {
          username = "";
          nickname = "";
          notice = $t("profile.confirmEmail");
          mode = "login";
        } else if (result.signed_in) {
          username = "";
          nickname = "";
          await onSynced();
        }
      }
    } catch (err) {
      error = String(err);
    } finally {
      busy = false;
    }
  }

  async function syncNow() {
    if (syncing) return;
    syncing = true;
    error = "";
    try {
      const status = await invoke("cloud_sync");
      onStatus(status);
      await onSynced();
      onToast($t("profile.synced"));
    } catch (err) {
      error = String(err);
      const status = await invoke("cloud_status").catch(() => null);
      if (status) onStatus(status);
    } finally {
      syncing = false;
    }
  }

  async function signOut() {
    if (busy) return;
    busy = true;
    error = "";
    try {
      const status = await invoke("cloud_sign_out");
      onStatus(status);
      notice = "";
      mode = "login";
      password = "";
      passwordConfirm = "";
      username = "";
      nickname = "";
      await onSynced();
    } catch (err) {
      error = String(err);
    } finally {
      busy = false;
    }
  }
</script>

<div class="profile">
  {#if signedIn}
    <div class="profile-scroll scroll">
      <section
        class="profile-banner"
        style={bannerUrl ? `--banner-image:url("${bannerUrl}");` : ""}
      >
        <div class="banner-content">
          <div class="profile-avatar">
            {#if user.avatar_url}
              <img src={user.avatar_url} alt={$t("profile.avatarAlt")} referrerpolicy="no-referrer" />
            {:else}
              <span>{initial}</span>
            {/if}
          </div>
          <div class="profile-identity">
            <span class="profile-kicker">{$t("profile.title")}</span>
            <h1>{user.nickname || user.display_name || user.username}</h1>
            <p>
              {#if user.username}<span>@{user.username}</span>{/if}
              {#if user.username && user.email} · {/if}
              {user.email}
            </p>
            {#if playingNow}
              <div class="profile-playing" role="status">
                <i class="running-dot"></i>
                <span>{playingNow.launching ? $t("profile.launchingNow") : $t("profile.playingNow")}</span>
                <strong>{playingNow.title}</strong>
              </div>
            {/if}
          </div>
        </div>
        <div class="profile-actions">
          <button class="primary" onclick={syncNow} disabled={syncing || cloud?.syncing}>
            {#if syncing || cloud?.syncing}
              <Spinner size={14} label={$t("profile.syncing")} />
            {:else}
              <Icon name="zap" size={14} />
              {$t("profile.sync")}
            {/if}
          </button>
          <button class="ghost" onclick={signOut} disabled={busy}>
            <Icon name="logout" size={14} />
            {$t("profile.signOut")}
          </button>
        </div>
      </section>

      {#if shownError}
        <div class="profile-error" role="alert">{shownError}</div>
      {/if}

      <section class="profile-stats">
        <div class="profile-stat">
          <Icon name="library" size={18} />
          <span>{$t("profile.totalGames")}</span>
          <strong>{totalGames}</strong>
        </div>
        <div class="profile-stat">
          <Icon name="gauge" size={18} />
          <span>{$t("profile.totalHours")}</span>
          <strong>{totalHours}</strong>
        </div>
        <div class="profile-stat wide">
          <Icon name="sparkles" size={18} />
          <span>{$t("profile.lastSync")}</span>
          <strong>{lastSyncText}</strong>
        </div>
      </section>

      <section class="profile-recent">
        <h2>{$t("profile.recent")}</h2>
        {#if recentGames.length}
          <div class="card-grid profile-grid">
            {#each recentGames as game (game.id)}
              <GameCard
                {game}
                {mediaBase}
                accent={accentFor(game)}
                {running}
                onClick={onSelectGame}
              />
            {/each}
          </div>
        {:else}
          <div class="profile-empty">{$t("profile.noRecent")}</div>
        {/if}
      </section>
    </div>
  {:else}
    <div class="profile-auth-wrap">
      <div class="profile-auth glass">
        <div class="auth-head">
          <div class="auth-icon"><Icon name="user" size={24} /></div>
          <div>
            <h1>{$t("profile.title")}</h1>
            <p>{$t("profile.subtitle")}</p>
          </div>
        </div>

        {#if cloud && !cloud.configured}
          <div class="profile-error" role="alert">{$t("profile.notConfigured")}</div>
        {:else}
          <form onsubmit={submit}>
            <label class="auth-field">
              <span>{$t("profile.email")}</span>
              <input
                type="email"
                autocomplete="email"
                bind:value={email}
                placeholder="tu@correo.com"
                required
                disabled={busy}
              />
            </label>
            {#if mode === "register"}
              <label class="auth-field">
                <span>{$t("profile.username")}</span>
                <input
                  type="text"
                  autocomplete="username"
                  autocapitalize="none"
                  spellcheck="false"
                  bind:value={username}
                  minlength="3"
                  maxlength="24"
                  placeholder={$t("profile.usernameHint")}
                  required
                  disabled={busy}
                />
              </label>
              <label class="auth-field">
                <span>{$t("profile.nickname")}</span>
                <input
                  type="text"
                  autocomplete="nickname"
                  bind:value={nickname}
                  minlength="2"
                  maxlength="40"
                  placeholder={$t("profile.nicknameHint")}
                  required
                  disabled={busy}
                />
              </label>
            {/if}
            <label class="auth-field">
              <span>{$t("profile.password")}</span>
              <input
                type="password"
                autocomplete={mode === "login" ? "current-password" : "new-password"}
                bind:value={password}
                minlength={mode === "register" ? 8 : undefined}
                placeholder={$t("profile.passwordHint")}
                required
                disabled={busy}
              />
            </label>
            {#if mode === "register"}
              <label class="auth-field">
                <span>{$t("profile.confirmPassword")}</span>
                <input
                  type="password"
                  autocomplete="new-password"
                  bind:value={passwordConfirm}
                  minlength="8"
                  placeholder={$t("profile.confirmPasswordHint")}
                  required
                  disabled={busy}
                />
              </label>
            {/if}
            {#if shownError}
              <div class="profile-error" role="alert">{shownError}</div>
            {/if}
            {#if notice}
              <div class="profile-notice" role="status">{notice}</div>
            {/if}
            <button class="primary auth-submit" type="submit" disabled={busy}>
              {#if busy}
                <Spinner size={14} />
              {/if}
              {mode === "login" ? $t("profile.signIn") : $t("profile.signUp")}
            </button>
          </form>
          <button class="auth-switch" type="button" onclick={() => switchMode(mode === "login" ? "register" : "login")}>
            {mode === "login" ? $t("profile.noAccount") : $t("profile.hasAccount")}
            <strong>{mode === "login" ? $t("profile.signUp") : $t("profile.signIn")}</strong>
          </button>
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .profile {
    height: 100%;
    min-height: 0;
    padding: 0;
    box-sizing: border-box;
    color: var(--text);
  }

  .profile-scroll {
    height: 100%;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .profile-banner {
    position: relative;
    overflow: hidden;
    min-height: 210px;
    padding: 26px;
    border-radius: var(--radius);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
    background:
      radial-gradient(circle at 15% 15%, color-mix(in srgb, var(--accent) 42%, transparent), transparent 46%),
      linear-gradient(135deg, #1c1c25, #0d0d12 68%);
    box-shadow: 0 18px 46px rgba(0, 0, 0, 0.28);
  }

  .profile-banner::before {
    content: "";
    position: absolute;
    inset: 0;
    background-image: var(--banner-image, none);
    background-size: cover;
    background-position: center;
    opacity: 0.55;
    filter: saturate(1.05);
  }

  .profile-banner::after {
    content: "";
    position: absolute;
    inset: 0;
    background: linear-gradient(to top, rgba(8, 8, 12, 0.93), rgba(8, 8, 12, 0.12) 72%);
  }

  .banner-content,
  .profile-actions {
    position: relative;
    z-index: 1;
  }

  .banner-content {
    display: flex;
    align-items: center;
    gap: 18px;
    min-width: 0;
  }

  .profile-avatar {
    width: 92px;
    height: 92px;
    flex: 0 0 92px;
    overflow: hidden;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--accent) 60%, #17171f);
    border: 2px solid rgba(255, 255, 255, 0.25);
    box-shadow: 0 8px 26px rgba(0, 0, 0, 0.35);
    font-size: 34px;
    font-weight: 700;
  }

  .profile-avatar img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .profile-identity {
    min-width: 0;
  }

  .profile-kicker {
    font-size: 11px;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: rgba(255, 255, 255, 0.68);
  }

  .profile-identity h1 {
    margin: 3px 0 2px;
    font-size: clamp(24px, 3.4vw, 42px);
    line-height: 1.05;
    letter-spacing: -0.03em;
    overflow-wrap: anywhere;
  }

  .profile-identity p {
    margin: 0;
    color: rgba(255, 255, 255, 0.76);
    font-size: 13px;
    overflow-wrap: anywhere;
  }

  .profile-playing {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    margin-top: 10px;
    padding: 5px 10px;
    border-radius: 9px;
    background: var(--glass);
    backdrop-filter: blur(18px);
    color: rgba(255, 255, 255, 0.82);
    font-size: 12px;
    max-width: 100%;
  }

  .profile-playing :global(.running-dot) {
    width: 6px;
    height: 6px;
    box-shadow: none;
  }

  .profile-playing strong {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: #fff;
    font-weight: 600;
  }
  
  .profile-actions {
      display: flex;
      flex-direction: row;
      justify-content: flex-end;
    gap: 8px;
  }

  .profile-actions button,
  .auth-submit {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    min-height: 36px;
  }

  .profile-actions :global(svg),
  .profile-actions :global(.spinner),
  .auth-submit :global(.spinner) {
    flex: 0 0 auto;
  }

  .profile-error,
  .profile-notice {
    padding: 11px 13px;
    border-radius: 10px;
    font-size: 13px;
    line-height: 1.4;
    overflow-wrap: anywhere;
  }

  .profile-error {
    background: color-mix(in srgb, var(--danger) 18%, rgba(0, 0, 0, 0.35));
    border: 1px solid color-mix(in srgb, var(--danger) 45%, transparent);
    color: #ffd9d9;
  }

  .profile-notice {
    background: color-mix(in srgb, var(--ok) 16%, rgba(0, 0, 0, 0.35));
    border: 1px solid color-mix(in srgb, var(--ok) 42%, transparent);
    color: #d9ffe9;
  }

  .profile-stats {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 12px;
  }

  .profile-stat {
    min-width: 0;
    padding: 16px;
    border-radius: var(--radius);
    display: grid;
    grid-template-columns: auto 1fr;
    align-items: center;
    gap: 4px 10px;
    background: var(--glass);
    border: none;
    backdrop-filter: blur(18px);
    -webkit-backdrop-filter: blur(18px);
  }

  .profile-stat :global(svg) {
    grid-row: span 2;
    color: var(--muted);
  }

  .profile-stat span {
    color: var(--muted);
    font-size: 12px;
  }

  .profile-stat strong {
    font-size: 22px;
    line-height: 1.1;
    font-variant-numeric: tabular-nums;
    overflow-wrap: anywhere;
  }

  .profile-stat.wide strong {
    font-size: 15px;
    line-height: 1.25;
  }

  .profile-recent {
    padding: 18px 18px 20px;
    border-radius: var(--radius);
    background: var(--glass);
    border: none;
    backdrop-filter: blur(18px);
    -webkit-backdrop-filter: blur(18px);
  }

  .profile-recent h2 {
    margin: 0 0 14px;
    font-size: 17px;
    letter-spacing: -0.01em;
  }

  .profile-grid {
    padding: 4px;
  }

  .profile-empty {
    padding: 22px 4px 8px;
    color: var(--muted);
    font-size: 13px;
  }

  .profile-auth-wrap {
    height: 100%;
    display: grid;
    place-items: center;
    padding: 20px;
    box-sizing: border-box;
    overflow-y: auto;
  }

  .profile-auth {
    width: min(440px, 100%);
    padding: 28px;
    display: flex;
    flex-direction: column;
    gap: 20px;
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.3);
  }

  .auth-head {
    display: flex;
    align-items: center;
    gap: 14px;
  }

  .auth-icon {
    width: 52px;
    height: 52px;
    flex: 0 0 52px;
    border-radius: 16px;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--accent) 26%, transparent);
    color: var(--accent);
    display: none;
  }

  .auth-head h1 {
    margin: 0 0 3px;
    font-size: 24px;
    letter-spacing: -0.02em;
  }

  .auth-head p {
    margin: 0;
    color: var(--muted);
    font-size: 13px;
    line-height: 1.35;
  }

  .profile-auth form {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .auth-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .auth-field span {
    color: var(--muted);
    font-size: 12px;
  }

  .auth-field input {
    height: 40px;
    padding: 0 12px;
    border-radius: 10px;
    border: none;
    background: rgba(0, 0, 0, 0.28);
    color: var(--text);
    font: inherit;
    font-size: 14px;
    outline: none;
  }


  .auth-field input::placeholder {
    color: color-mix(in srgb, var(--muted) 75%, transparent);
  }

  .auth-submit {
    margin-top: 4px;
    min-height: 40px;
    width: 100%;
  }

  .auth-switch {
    padding: 0;
    border: none;
    background: none;
    color: var(--muted);
    font: inherit;
    font-size: 13px;
    text-align: center;
    cursor: pointer;
  }

  .auth-switch strong {
    margin-left: 4px;
    color: var(--accent);
  }

  .auth-switch:hover strong {
    text-decoration: underline;
  }

  @media (max-width: 760px) {
    .profile-banner {
      align-items: flex-start;
      flex-direction: column;
    }

    .profile-actions {
      justify-content: flex-start;
    }

    .profile-stats {
      grid-template-columns: 1fr;
    }
  }
</style>
