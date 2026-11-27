<script>
  // The rail (design/system/components/SideNav): the sheep mark and the app
  // name, Compose, All inboxes, then each account with its folders and their
  // unread counts, Settings and the version at the foot. Below 720px it is
  // icons only and the labels become tooltips.
  import { onMount } from "svelte";
  import sheep from "../../assets/ewe-mark.svg?raw";
  import Icon from "./ui/Icon.svelte";
  import { app, view, ROLE_ICON, selectFolder, startCompose, openSettings } from "../state.svelte.js";

  let version = $state("");
  let narrow = $state(false);
  onMount(() => {
    import("@tauri-apps/api/app")
      .then((m) => m.getVersion())
      .then((v) => (version = v))
      .catch(() => {}); // the dev server outside Tauri
    const mq = window.matchMedia("(max-width: 720px)");
    const set = () => (narrow = mq.matches);
    set();
    mq.addEventListener("change", set);
    return () => mq.removeEventListener("change", set);
  });

  const selected = (account, folder) => app.route === "mail" && app.sel.account === account && (app.sel.folder === folder.id || app.sel.folder === folder.role);
  const allSelected = $derived(app.route === "mail" && !app.sel.account);
  const count = (n) => (n > 99 ? "99+" : String(n));
  // the account's line: its state when something is wrong
  const stateWord = (a) =>
    ({ connecting: "Connecting…", offline: "Offline", auth: "Sign in again", keyring: "No password", scope: "Read-only", error: "Not answering" })[a.state] || "";
  // a folder with nothing worth a glance stays out of the rail (Gmail's All mail, Important)
  const shown = (list) => list.filter((f) => f.role !== "important");
</script>

<nav class="ewe-sidenav" aria-label="ewe Mail folders">
  <div class="ewe-sidenav__brand">
    <span class="ewe-sidenav__logo" aria-hidden="true">{@html sheep}</span>
    <span class="ewe-sidenav__name">ewe Mail</span>
  </div>

  <button
    type="button"
    class="ewe-btn ewe-btn--primary compose-btn"
    title={narrow ? "Compose (c)" : undefined}
    disabled={!view.senders.length}
    onclick={() => startCompose()}
  >
    <Icon name="compose" />
    <span class="compose-btn__label">Compose</span>
  </button>

  <div class="ewe-sidenav__group rail__scroll">
    {#if app.accounts.length}
      <button
        class="ewe-navitem"
        class:is-selected={allSelected}
        aria-current={allSelected ? "page" : undefined}
        title={narrow ? "All inboxes" : undefined}
        onclick={() => selectFolder(null, "inbox")}
      >
        <Icon name="mails" />
        <span class="ewe-navitem__label">All inboxes</span>
        {#if view.unreadTotal}
          <span class="ewe-badge ewe-badge--solid ewe-badge--accent nav-count" aria-label="{view.unreadTotal} unread"><span class="ewe-badge__label">{count(view.unreadTotal)}</span></span>
        {/if}
      </button>
    {/if}

    {#each app.accounts as a (a.id)}
      {@const word = stateWord(a)}
      <div class="rail__account" title={narrow ? `${a.email}${word ? ` · ${word}` : ""}` : undefined}>
        <span class="rail__email">{a.email}</span>
        {#if word}
          <span class="rail__state" class:is-warn={a.state !== "connecting" && a.state !== "offline"}>{word}</span>
        {/if}
        {#if a.state === "connecting"}
          <span class="ewe-spinner ewe-spinner--sm rail__spin" aria-hidden="true"></span>
        {:else if word}
          <Icon name={a.state === "offline" ? "wifiOff" : "warning"} size="sm" class="rail__glyph" />
        {/if}
      </div>
      {#each shown(app.folders[a.id] || []) as f (f.id)}
        {@const on = selected(a.id, f)}
        <button
          class="ewe-navitem"
          class:is-selected={on}
          class:is-nested={f.depth > 0}
          style={f.depth > 1 ? `--depth: ${f.depth}` : undefined}
          aria-current={on ? "page" : undefined}
          title={narrow ? `${f.name} · ${a.email}` : undefined}
          onclick={() => selectFolder(a.id, f.id)}
        >
          <Icon name={ROLE_ICON[f.role] || "folder"} />
          <span class="ewe-navitem__label">{f.name}</span>
          {#if f.unread && f.role !== "trash" && f.role !== "spam" && f.role !== "sent"}
            <span class="ewe-badge nav-count {f.role === 'inbox' ? 'ewe-badge--solid ewe-badge--accent' : ''}" aria-label="{f.unread} unread"><span class="ewe-badge__label">{count(f.unread)}</span></span>
          {/if}
        </button>
      {:else}
        {#if a.state !== "error" && a.state !== "auth" && a.state !== "keyring"}
          <div class="rail__loading"><span class="ewe-spinner ewe-spinner--sm"></span><span class="ewe-navitem__label">Reading folders…</span></div>
        {/if}
      {/each}
    {/each}
  </div>

  <div class="ewe-sidenav__foot">
    <button
      class="ewe-navitem"
      class:is-selected={app.route === "settings"}
      aria-current={app.route === "settings" ? "page" : undefined}
      title={narrow ? "Settings" : undefined}
      onclick={openSettings}
    >
      <Icon name="settings" />
      <span class="ewe-navitem__label">Settings</span>
    </button>
    {#if version}<div class="ewe-sidenav__version">ewe Mail {version}</div>{/if}
  </div>
</nav>
