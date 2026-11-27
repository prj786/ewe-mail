<script>
  /**
   * Writing a message: From (the accounts that can send), To/Cc/Bcc as
   * chips, Subject, the text, attachments (a button, or files dropped on the
   * window), Send and Discard. In the pane for a new message; under the
   * thread for a reply or a forward. Ctrl+Enter sends; Esc discards an empty
   * one. What is typed is kept in local storage as it goes.
   */
  import { onMount, tick } from "svelte";
  import Icon from "./ui/Icon.svelte";
  import AddressField from "./AddressField.svelte";
  import { app, view, setComposeAccount, saveDraft, sendCompose, discardCompose, attachPick, removeAttachment, sendProblem } from "../state.svelte.js";
  import { fileSize, fileIcon, fullName } from "../mail.js";

  let { compose } = $props();
  const c = $derived(compose);
  const inline = $derived(c.inline);
  const title = $derived(({ reply: "Reply", replyAll: "Reply all", forward: "Forward", new: "New message" })[c.mode] || "New message");
  const problem = $derived(sendProblem(c));
  const saidSomething = $derived(!!String(c.text).replace(/\n\n-- \n[\s\S]*$/, "").replace(/\n\nOn .+ wrote:\n[\s\S]*$/, "").replace(/\n\n-{5,}[\s\S]*$/, "").trim());

  let body = $state(null);
  let subjectField = $state(null);
  let confirm = $state(false);

  function fit() {
    if (!body) return;
    body.style.height = "auto";
    body.style.height = `${body.scrollHeight}px`;
  }
  function onKey(e) {
    if (e.key === "Enter" && e.ctrlKey && !e.shiftKey && !e.altKey) {
      e.preventDefault();
      sendCompose();
    } else if (e.key === "Escape") {
      e.stopPropagation();
      discard();
    }
  }
  function discard() {
    if (saidSomething || c.attachments.length) confirm = true;
    else discardCompose(true);
  }

  onMount(() => {
    tick().then(() => {
      fit();
      // a reply knows who it is to: start writing; a new message starts at To
      if (c.mode !== "new" || c.restored) {
        body?.focus();
        body?.setSelectionRange(0, 0);
      }
    });
  });
  $effect(() => {
    void c.text;
    tick().then(fit);
  });
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form
  class="compose"
  class:compose--inline={inline}
  aria-label={title}
  onkeydown={onKey}
  onsubmit={(e) => {
    e.preventDefault();
    sendCompose();
  }}
>
  <header class="compose__head">
    <h2 class="compose__title">{title}</h2>
    {#if c.restored}<span class="ewe-badge ewe-badge--info"><span class="ewe-badge__label">Draft</span></span>{/if}
    <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost ewe-iconbtn--sm" title="Discard (Esc)" aria-label="Discard" onclick={discard}><Icon name="x" /></button>
  </header>

  <div class="compose__fields">
    {#if view.senders.length > 1 || !view.senders.some((a) => a.id === c.account)}
      <label class="compose__row">
        <span class="addr__label">From</span>
        <select class="ewe-input compose__from" value={c.account} onchange={(e) => setComposeAccount(e.currentTarget.value)}>
          {#each view.senders as a (a.id)}
            <option value={a.id}>{a.name ? `${a.name} <${a.email}>` : a.email}</option>
          {/each}
          {#if !view.senders.some((a) => a.id === c.account)}
            {@const a = view.account(c.account)}
            <option value={c.account} disabled>{a ? `${a.email} — can’t send` : "No account"}</option>
          {/if}
        </select>
      </label>
    {/if}
    <div class="compose__row compose__row--addr">
      <AddressField label="To" bind:people={c.to} placeholder="Name or address" autofocus={c.mode === "new" && !c.restored && !c.to.length} changed={saveDraft} />
      {#if !c.showCc}
        <button type="button" class="ewe-btn ewe-btn--ghost ewe-btn--sm compose__cc" onclick={() => (c.showCc = true)}>Cc / Bcc</button>
      {/if}
    </div>
    {#if c.showCc}
      <div class="compose__row compose__row--addr"><AddressField label="Cc" bind:people={c.cc} changed={saveDraft} /></div>
      <div class="compose__row compose__row--addr"><AddressField label="Bcc" bind:people={c.bcc} changed={saveDraft} /></div>
    {/if}
    <label class="compose__row">
      <span class="addr__label">Subject</span>
      <span class="ewe-input compose__subject">
        <input bind:this={subjectField} type="text" bind:value={c.subject} oninput={saveDraft} placeholder="Subject" aria-label="Subject" />
      </span>
    </label>
  </div>

  <textarea
    bind:this={body}
    bind:value={c.text}
    class="compose__body"
    aria-label="Message"
    placeholder="Write your message"
    spellcheck="true"
    oninput={() => {
      fit();
      saveDraft();
    }}
  ></textarea>

  {#if c.attachments.length}
    <div class="compose__files" aria-label="Attachments">
      {#each c.attachments as a, i (a.token + i)}
        <div class="ewe-file">
          <Icon name={fileIcon("", a.name)} />
          <div class="ewe-file__body">
            <span class="ewe-file__name" title={a.name}>{a.name}</span>
            <span class="ewe-file__meta">{fileSize(a.size)}</span>
          </div>
          <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost ewe-iconbtn--sm" title="Remove" aria-label="Remove {a.name}" onclick={() => removeAttachment(i)}><Icon name="x" /></button>
        </div>
      {/each}
    </div>
  {/if}
  {#if c.forward && c.reply}
    <p class="compose__note">The original message’s attachments go along.</p>
  {/if}

  <footer class="compose__foot">
    <button type="submit" class="ewe-btn ewe-btn--primary" disabled={!!problem} title={problem || "Send (Ctrl+Enter)"}>
      <Icon name="send" /> Send
    </button>
    <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost" title="Attach files…" aria-label="Attach files" onclick={attachPick}><Icon name="paperclip" /></button>
    <span class="compose__hint">
      {#if problem}{problem}{:else}<span class="ewe-kbd-combo"><kbd class="ewe-kbd">Ctrl</kbd>+<kbd class="ewe-kbd">Enter</kbd> sends</span>{/if}
    </span>
    <button type="button" class="ewe-btn ewe-btn--ghost" onclick={discard}>Discard</button>
  </footer>
</form>

{#if confirm}
  {#await import("./ui/Dialog.svelte") then { default: Dialog }}
    <Dialog
      title="Discard this message?"
      icon="trash"
      tone="danger"
      confirm="Discard"
      onCancel={() => (confirm = false)}
      onConfirm={() => {
        confirm = false;
        discardCompose();
      }}
    >
      {#if c.to.length}What you wrote to {fullName(c.to[0])}{c.to.length > 1 ? " and others" : ""} will be lost.{:else}What you wrote will be lost.{/if}
    </Dialog>
  {/await}
{/if}
