<script>
  /**
   * Settings (design/system/components/SettingsPage): pictures in mail,
   * when a message counts as read, a signature per account, and the
   * accounts themselves — which are ewe Sync's to change.
   */
  import Icon from "./ui/Icon.svelte";
  import Toggle from "./ui/Toggle.svelte";
  import { app, view, saveSetting, openSync, refreshAccounts } from "../state.svelte.js";

  const stateWord = (a) =>
    ({ ok: "Connected", connecting: "Connecting…", offline: "Offline", auth: "Sign in again", keyring: "No password in the keyring", scope: "Read-only — reconnect to send", error: a.message || "Not answering" })[a.state] || a.state;

  // a signature is saved when the field is left, not on every letter
  const sigOf = (a) => app.settings.signatures?.[a.email] || "";
  function saveSig(a, value) {
    if (value === sigOf(a)) return;
    saveSetting(`signatures.${a.email}`, value);
  }
</script>

<div class="scroll">
  <div class="page">
    <header class="ewe-headerbar ewe-headerbar--page">
      <div class="ewe-headerbar__titles">
        <h1 class="ewe-headerbar__title">Settings</h1>
      </div>
    </header>

    <section class="group" aria-labelledby="s-read">
      <div class="ewe-section"><span class="ewe-section__title ewe-section__title--overline" id="s-read">Reading</span></div>
      <div class="ewe-list">
        <div class="ewe-row">
          <span class="ewe-row__lead"><Icon name="image" /></span>
          <span class="ewe-row__text">
            <span class="ewe-row__title">Always show pictures</span>
            <span class="ewe-row__desc">Pictures from the web tell the sender you opened the message. Off, each message asks first.</span>
          </span>
          <span class="ewe-row__trail">
            <Toggle on={app.settings.remote_images === "always"} label="Always show pictures" toggled={(on) => saveSetting("remote_images", on ? "always" : "ask")} />
          </span>
        </div>
        <div class="ewe-row">
          <span class="ewe-row__lead"><Icon name="mailOpen" /></span>
          <span class="ewe-row__text">
            <span class="ewe-row__title">Mark as read when opened</span>
            <span class="ewe-row__desc">Off, a message stays unread until you mark it (u).</span>
          </span>
          <span class="ewe-row__trail">
            <Toggle on={app.settings.mark_read === "open"} label="Mark as read when opened" toggled={(on) => saveSetting("mark_read", on ? "open" : "manual")} />
          </span>
        </div>
      </div>
    </section>

    <section class="group" aria-labelledby="s-sig">
      <div class="ewe-section"><span class="ewe-section__title ewe-section__title--overline" id="s-sig">Signatures</span></div>
      {#if app.accounts.length}
        <div class="ewe-list">
          {#each app.accounts as a (a.id)}
            <label class="ewe-row ewe-row--block">
              <span class="ewe-row__text">
                <span class="ewe-row__title">{a.email}</span>
                <span class="ewe-row__desc">Added under what you write, once.</span>
              </span>
              <span class="ewe-input ewe-input--multiline sig">
                <textarea class="sig__text" rows="2" value={sigOf(a)} placeholder="No signature" aria-label="Signature for {a.email}" onblur={(e) => saveSig(a, e.currentTarget.value)}></textarea>
              </span>
            </label>
          {/each}
        </div>
      {:else}
        <p class="note">Signatures belong to accounts. Add one first.</p>
      {/if}
    </section>

    <section class="group" aria-labelledby="s-acc">
      <div class="ewe-section">
        <span class="ewe-section__title ewe-section__title--overline" id="s-acc">Accounts</span>
        <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost ewe-iconbtn--sm" title="Read again" aria-label="Read the accounts again" onclick={refreshAccounts}><Icon name="refresh" /></button>
      </div>
      <div class="ewe-list">
        {#each app.accounts as a (a.id)}
          <div class="ewe-row">
            <span class="ewe-row__lead"><Icon name={a.kind === "gmail" ? "globe" : "atSign"} /></span>
            <span class="ewe-row__text">
              <span class="ewe-row__title">{a.name ? `${a.name} · ${a.email}` : a.email}</span>
              <span class="ewe-row__desc" class:is-warn={a.state !== "ok" && a.state !== "connecting"}>{a.kind === "gmail" ? "Gmail" : "IMAP"} · {stateWord(a)}</span>
            </span>
            {#if a.state === "scope" || a.state === "auth"}
              <span class="ewe-row__trail"><button type="button" class="ewe-btn ewe-btn--secondary ewe-btn--sm" onclick={() => openSync(a.kind === "gmail" ? "google" : "mail")}>{a.state === "scope" ? "Reconnect" : "Sign in"}</button></span>
            {/if}
          </div>
        {:else}
          <div class="ewe-row">
            <span class="ewe-row__lead"><Icon name="mail" /></span>
            <span class="ewe-row__text"><span class="ewe-row__title">No accounts yet</span></span>
          </div>
        {/each}
        <div class="ewe-row">
          <span class="ewe-row__lead"><Icon name="plus" /></span>
          <span class="ewe-row__text">
            <span class="ewe-row__title">Accounts are added in ewe Sync</span>
            <span class="ewe-row__desc">Gmail through Google, anything else with its servers and password.</span>
          </span>
          <span class="ewe-row__trail">
            {#if app.google.client && !app.google.signed_in}
              <button type="button" class="ewe-btn ewe-btn--secondary ewe-btn--sm" onclick={() => openSync("google")}>Connect Google</button>
            {/if}
            <button type="button" class="ewe-btn ewe-btn--secondary ewe-btn--sm" disabled={!app.syncApp} onclick={() => openSync("mail")}>Add a mail account</button>
          </span>
        </div>
      </div>
      {#if !app.syncApp}<p class="note">ewe Sync isn’t installed. Install it with Komble to add accounts.</p>{/if}
    </section>

    <section class="group" aria-labelledby="s-keys">
      <div class="ewe-section"><span class="ewe-section__title ewe-section__title--overline" id="s-keys">Keys</span></div>
      <div class="ewe-list keys">
        {#each [
          ["c", "Compose"], ["/", "Search"], ["j", "Next"], ["k", "Previous"], ["Enter", "Open"], ["e", "Archive"], ["#", "Delete"],
          ["r", "Reply"], ["a", "Reply all"], ["f", "Forward"], ["s", "Star"], ["u", "Read / unread"], ["Esc", "Back"], ["Ctrl+Enter", "Send"]
        ] as [k, what] (k)}
          <div class="ewe-row ewe-row--dense keys__row">
            <span class="ewe-row__text"><span class="ewe-row__title">{what}</span></span>
            <span class="ewe-row__trail"><span class="ewe-kbd-combo">{#each k.split("+") as part, i}{#if i}+{/if}<kbd class="ewe-kbd">{part}</kbd>{/each}</span></span>
          </div>
        {/each}
      </div>
    </section>
  </div>
</div>
