<script>
  import { onMount, tick } from "svelte";
  import * as api from "./lib/api.js";
  import {
    app, view, boot, onEvent, onFocus, takeLaunch, startCompose, openSync, closeThread, moveHilite, keyAction, attachDropped,
    continueDraft, dropDraft, flushAll, refreshAccounts
  } from "./lib/state.svelte.js";
  import { watchTheme } from "./lib/theme.js";
  import { when } from "./lib/mail.js";
  import Rail from "./lib/components/Rail.svelte";
  import MailList from "./lib/components/MailList.svelte";
  import Thread from "./lib/components/Thread.svelte";
  import Compose from "./lib/components/Compose.svelte";
  import Settings from "./lib/components/Settings.svelte";
  import Toasts from "./lib/components/Toasts.svelte";
  import Icon from "./lib/components/ui/Icon.svelte";
  import Empty from "./lib/components/ui/Empty.svelte";

  // The look, live (lib/theme.js): `ewe-theme show` at start, on focus, and
  // whenever the DE's user-theme.json changes — its whole content is the key.
  const themeKey = async () => JSON.stringify((await api.dePrefs()) ?? null);

  let searchField = $state(null);
  const paneCompose = $derived(app.compose && !app.compose.inline ? app.compose : null);
  const detail = $derived(!!app.open || !!paneCompose);

  // ── keys (PLAN §3.4) ────────────────────────────────────────────────────
  const typing = (el) => el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable);
  function globalKey(e) {
    if (e.key === "Escape") {
      if (typing(e.target) && e.target.closest(".compose")) return; // the compose decides
      keyAction("back");
      return;
    }
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    if (typing(e.target)) return;
    if (app.route !== "mail") return;
    const k = e.key;
    const map = {
      c: () => startCompose(),
      "/": () => findInList(),
      j: () => moveHilite(1),
      k: () => moveHilite(-1),
      ArrowDown: () => moveHilite(1),
      ArrowUp: () => moveHilite(-1),
      Enter: () => keyAction("open"),
      e: () => keyAction("archive"),
      "#": () => keyAction("delete"),
      Delete: () => keyAction("delete"),
      r: () => keyAction("reply"),
      a: () => keyAction("replyAll"),
      f: () => keyAction("forward"),
      s: () => keyAction("star"),
      u: () => keyAction("unread")
    };
    const fn = map[k];
    if (!fn) return;
    e.preventDefault();
    fn();
  }
  // in one-pane mode the search field is behind the open conversation
  async function findInList() {
    if (searchField && searchField.offsetParent === null) {
      closeThread();
      await tick();
    }
    searchField?.focus();
    searchField?.select();
  }

  onMount(() => {
    const off = [];
    off.push(watchTheme(themeKey, 4000));
    const tick30 = setInterval(() => (app.now = Date.now()), 30000);
    off.push(() => clearInterval(tick30));
    const focus = () => onFocus();
    window.addEventListener("focus", focus);
    off.push(() => window.removeEventListener("focus", focus));
    // a held message goes before the window does
    const leaving = () => flushAll();
    window.addEventListener("pagehide", leaving);
    window.addEventListener("beforeunload", leaving);
    off.push(() => window.removeEventListener("pagehide", leaving));
    off.push(() => window.removeEventListener("beforeunload", leaving));

    (async () => {
      off.push(await api.listen("mail", (e) => onEvent(e.payload)));
      off.push(await api.listen("launch", () => takeLaunch()));
      // pagehide cannot wait for a send; the window's close can be held
      off.push(await api.onCloseHeld(() => app.outbox.length > 0, flushAll));
      off.push(
        await api.onFileDrop((e) => {
          if (e.type === "enter" || e.type === "over") app.dropping = !!app.compose;
          else if (e.type === "leave") app.dropping = false;
          else if (e.type === "drop") {
            const was = app.dropping;
            app.dropping = false;
            if (was) attachDropped(e.paths);
          }
        })
      );
      await boot();
    })();
    return () => off.forEach((u) => u && u());
  });
</script>

<svelte:window onkeydown={globalKey} />

<div class="ewe-appwin">
  <Rail />
  <main class="ewe-appwin__pane">
    {#each view.banners as b (b.id)}
      <div class="ewe-alert ewe-alert--banner {b.tone ? `ewe-alert--${b.tone}` : ''}" role="status">
        <Icon name={b.icon} />
        <div class="ewe-alert__body">
          <span class="ewe-alert__title">{b.title}</span>
          {#if b.desc}<span class="ewe-alert__desc">{b.desc}</span>{/if}
        </div>
        {#if b.action}
          <button type="button" class="ewe-btn ewe-btn--secondary ewe-btn--sm" onclick={b.action.run}>{b.action.label}</button>
        {/if}
      </div>
    {/each}

    {#if app.boot === "starting"}
      <div class="center" role="status">
        <span class="ewe-spinner ewe-spinner--xl"></span>
        <span class="center__text">Reading your accounts…</span>
      </div>
    {:else if app.boot === "failed"}
      <div class="center">
        <Empty icon="alert" title="Couldn’t read the accounts" desc={app.error || "The mail tools didn’t answer."}>
          <button type="button" class="ewe-btn ewe-btn--secondary" onclick={boot}>Try again</button>
        </Empty>
      </div>
    {:else if app.route === "settings"}
      <Settings />
    {:else if !view.hasAccounts}
      <div class="center">
        <Empty icon="mail" title="No mail accounts yet" desc="Accounts are added in ewe Sync: Gmail through Google, anything else with its servers and password.">
          <!-- ewe Sync's Google page also says where your own client file goes
               when there is none yet, so the button is always there -->
          <button type="button" class="ewe-btn ewe-btn--primary" disabled={!app.syncApp} onclick={() => openSync("google")}>Connect Google</button>
          <button type="button" class="ewe-btn ewe-btn--secondary" disabled={!app.syncApp} onclick={() => openSync("mail")}>Add a mail account</button>
        </Empty>
        {#if !app.syncApp}
          <p class="note">ewe Sync isn’t installed. Install it with Komble, then come back.</p>
        {:else}
          <button type="button" class="ewe-btn ewe-btn--ghost ewe-btn--sm" onclick={refreshAccounts}>I’ve added one</button>
        {/if}
      </div>
    {:else}
      <div class="split" class:is-detail={detail}>
        <MailList bind:searchField />
        {#if paneCompose}
          <section class="split__detail" aria-label="New message">
            <Compose compose={paneCompose} />
          </section>
        {:else if app.open}
          <Thread />
        {:else}
          <section class="split__detail" aria-label="Nothing open">
            <div class="center">
              <Empty icon="mailOpen" title="Choose a conversation" desc="Or write a new message. The keys: j and k move, Enter opens, c writes.">
                <button type="button" class="ewe-btn ewe-btn--secondary" disabled={!view.senders.length} onclick={() => startCompose()}>
                  <Icon name="compose" /> New message
                </button>
              </Empty>
              {#if app.localDrafts.length}
                <div class="drafts" aria-label="Unsent drafts">
                  <div class="ewe-section"><span class="ewe-section__title ewe-section__title--overline">Unsent drafts</span></div>
                  <div class="ewe-list">
                    {#each app.localDrafts as d (d.id)}
                      <div class="ewe-row ewe-row--interactive drafts__row">
                        <span class="ewe-row__lead"><Icon name="fileText" /></span>
                        <button type="button" class="ewe-row__text drafts__open" onclick={() => continueDraft(d.id)}>
                          <span class="ewe-row__title">{d.subject || "(no subject)"}</span>
                          <span class="ewe-row__desc">{d.to?.length ? `To ${d.to.map((p) => p.name || p.email).join(", ")} · ` : ""}{when(d.saved, app.now)}</span>
                        </button>
                        <span class="ewe-row__trail">
                          <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost ewe-iconbtn--sm is-danger" title="Discard" aria-label="Discard this draft" onclick={() => dropDraft(d.id)}><Icon name="trash" /></button>
                        </span>
                      </div>
                    {/each}
                  </div>
                </div>
              {/if}
            </div>
          </section>
        {/if}
      </div>
    {/if}

    {#if app.dropping}
      <div class="dropveil" aria-hidden="true">
        <div class="ewe-drop is-dragover">
          <Icon name="paperclip" />
          <span class="ewe-drop__title">Drop to attach</span>
        </div>
      </div>
    {/if}
  </main>
</div>
<Toasts />
