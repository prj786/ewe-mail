<script>
  /**
   * The reading pane: the open conversation's messages stacked, the newest
   * open and the older ones collapsed to a line, with the thread's actions
   * on top and — when one is being written — the reply under it.
   */
  import { tick } from "svelte";
  import Icon from "./ui/Icon.svelte";
  import Empty from "./ui/Empty.svelte";
  import Menu from "./ui/Menu.svelte";
  import MessageView from "./MessageView.svelte";
  import Compose from "./Compose.svelte";
  import {
    app, view, closeThread, replyTo, archiveRow, deleteRow, moveRow, moveTargets, toggleStar, markRow, openRow
  } from "../state.svelte.js";

  const o = $derived(app.open);
  const row = $derived(view.openRow);
  const msgs = $derived(o?.messages ?? []);
  const newest = $derived(msgs[msgs.length - 1] ?? null);
  const subject = $derived(msgs[0]?.subject || row?.subject || "(no subject)");
  const canWrite = $derived(view.senders.length > 0);
  const inline = $derived(app.compose?.inline ? app.compose : null);

  // the star and unread of the whole conversation, from its row (the list
  // knows) or its messages (a thread opened from a launch has no row)
  const starred = $derived(row ? row.starred : msgs.some((m) => m.starred));
  const rowLike = $derived(
    row ?? (o ? { key: o.key, account: o.account, folder: o.folder, thread: o.thread, ids: msgs.map((m) => m.id), subject, unread: msgs.some((m) => m.unread), starred } : null)
  );

  const more = $derived([
    { label: starred ? "Unstar" : "Star", icon: starred ? "starOff" : "star", run: () => toggleStar(rowLike) },
    { label: "Mark unread", icon: "mail", run: () => markRow(rowLike, "unread") },
    { label: "Mark as spam", icon: "spam", run: () => moveRow(rowLike, "spam") },
    ...(moveTargets(rowLike).length ? [{ divider: true }] : []),
    ...moveTargets(rowLike).map((f) => ({ label: `Move to ${f.name}`, icon: "folderInput", run: () => moveRow(rowLike, f.id, f.name) }))
  ]);

  let scroller = $state(null);
  // a reply opens under the thread: bring it into view
  $effect(() => {
    if (inline && scroller) tick().then(() => scroller.scrollTo({ top: scroller.scrollHeight, behavior: "smooth" }));
  });
  $effect(() => {
    void o?.key;
    if (scroller) scroller.scrollTop = 0;
  });
</script>

<section class="split__detail" aria-label="Conversation">
  {#if o}
    <header class="convhead">
      <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost convhead__back" title="Back to the list (Esc)" aria-label="Back to the list" onclick={closeThread}>
        <Icon name="arrowLeft" />
      </button>
      <div class="convhead__text">
        <h2 class="convhead__name">{subject}</h2>
        {#if msgs.length > 1}<span class="convhead__sub">{msgs.length} messages</span>{/if}
      </div>
      <span class="convhead__actions">
        <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost" title="Archive (e)" aria-label="Archive" disabled={!rowLike} onclick={() => archiveRow(rowLike)}><Icon name="archive" /></button>
        <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost is-danger" title="Delete (#)" aria-label="Delete" disabled={!rowLike} onclick={() => deleteRow(rowLike)}><Icon name="trash" /></button>
        <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost" class:is-starred={starred} title={starred ? "Unstar (s)" : "Star (s)"} aria-label={starred ? "Unstar" : "Star"} disabled={!rowLike} onclick={() => toggleStar(rowLike)}><Icon name={starred ? "starOff" : "star"} /></button>
        <Menu label="More" items={more} disabled={!rowLike} />
      </span>
    </header>

    <div class="conv" bind:this={scroller}>
      {#if o.loading}
        <div class="conv__note" role="status"><span class="ewe-spinner ewe-spinner--sm"></span> Opening…</div>
      {:else if o.error}
        <Empty icon="alert" title="Couldn’t open this conversation" desc={o.error}>
          <button type="button" class="ewe-btn ewe-btn--secondary" onclick={() => openRow(rowLike)}>Try again</button>
        </Empty>
      {:else}
        <div class="thread">
          {#each msgs as m, i (m.id)}
            <MessageView message={m} expanded={view.isExpanded(m, i, msgs.length)} last={i === msgs.length - 1} />
          {/each}
        </div>

        {#if inline}
          <Compose compose={inline} />
        {:else if newest}
          <div class="thread__replies">
            <button type="button" class="ewe-btn ewe-btn--secondary" disabled={!canWrite} onclick={() => replyTo(newest, "reply")}><Icon name="reply" /> Reply</button>
            {#if (newest.to?.length ?? 0) + (newest.cc?.length ?? 0) > 1}
              <button type="button" class="ewe-btn ewe-btn--secondary" disabled={!canWrite} onclick={() => replyTo(newest, "replyAll")}><Icon name="replyAll" /> Reply all</button>
            {/if}
            <button type="button" class="ewe-btn ewe-btn--secondary" disabled={!canWrite} onclick={() => replyTo(newest, "forward")}><Icon name="forward" /> Forward</button>
          </div>
        {/if}
      {/if}
    </div>
  {/if}
</section>
