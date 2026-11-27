<script>
  /**
   * The conversation list: search on top, one row per thread — who wrote,
   * the subject, a line of the newest message, the time; unread in weight
   * with a dot, a star, a paperclip. Hovering a row shows its quick actions
   * where the time was. "Load more" asks for the next page by cursor.
   */
  import Icon from "./ui/Icon.svelte";
  import Empty from "./ui/Empty.svelte";
  import Avatar from "./Avatar.svelte";
  import {
    app, view, setQuery, openRow, loadMore, toggleStar, toggleRead, archiveRow, deleteRow, startCompose
  } from "../state.svelte.js";
  import { when, highlight } from "../mail.js";

  let { searchField = $bindable(null) } = $props();

  const q = $derived(app.query.trim());
  const lit = (text) => highlight(text, q);
  const first = (row) => row.people.find((p) => !view.isMine(p.email)) ?? row.people[0] ?? null;
  const act = (e, fn) => {
    e.stopPropagation();
    fn();
  };
  function rowKey(e, row) {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      openRow(row);
    }
  }
</script>

<aside class="split__list" aria-label="Conversations">
  <header class="listhead">
    <div class="listhead__text">
      <h1 class="listhead__title">{view.title}</h1>
      {#if view.subtitle}<span class="listhead__sub">{view.subtitle}</span>{/if}
    </div>
    {#if app.listBusy && app.listReady}
      <span class="ewe-spinner ewe-spinner--sm" aria-label="Refreshing"></span>
    {/if}
  </header>
  <label class="ewe-input listhead__search">
    <Icon name="search" />
    <input
      bind:this={searchField}
      value={app.query}
      oninput={(e) => setQuery(e.currentTarget.value)}
      onkeydown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          if (app.query) setQuery("");
          else e.currentTarget.blur();
        } else if (e.key === "Enter" || e.key === "ArrowDown") {
          e.preventDefault();
          e.currentTarget.blur();
          if (app.rows[0] && !app.hilite) app.hilite = app.rows[0].key;
        }
      }}
      type="text"
      placeholder="Search"
      aria-label="Search mail"
      spellcheck="false"
    />
    {#if app.query}
      <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost ewe-iconbtn--sm" title="Clear" aria-label="Clear the search" onclick={() => setQuery("")}>
        <Icon name="x" />
      </button>
    {/if}
  </label>

  {#if app.offline && app.listReady}
    <div class="listnote listnote--state"><Icon name="wifiOff" size="sm" /> Offline — showing what was here last</div>
  {/if}

  <div class="split__scroll" role="listbox" aria-label="Conversations">
    {#each app.rows as row (row.key)}
      {@const open = app.open?.key === row.key}
      <div
        class="row"
        class:is-selected={open}
        class:is-hilite={app.hilite === row.key && !open}
        class:is-unread={row.unread}
        role="option"
        tabindex="0"
        aria-selected={open}
        onclick={() => openRow(row)}
        onkeydown={(e) => rowKey(e, row)}
      >
        <Avatar person={first(row)} group={row.people.filter((p) => !view.isMine(p.email)).length > 1} />
        <span class="row__text">
          <span class="row__top">
            <span class="row__people">{view.names(row.people)}{#if row.count > 1}<span class="row__count">{row.count}</span>{/if}</span>
            <span class="row__time">{when(row.date, app.now)}</span>
          </span>
          <span class="row__subject">
            {#each lit(row.subject || "(no subject)") as p}{#if p.hit}<mark>{p.text}</mark>{:else}{p.text}{/if}{/each}
          </span>
          <span class="row__bottom">
            <span class="row__snippet">{#each lit(row.snippet || "") as p}{#if p.hit}<mark>{p.text}</mark>{:else}{p.text}{/if}{/each}</span>
            <span class="row__marks">
              {#if row.attachments}<Icon name="paperclip" size="sm" label="Has attachments" />{/if}
              {#if row.starred}<Icon name="star" size="sm" class="is-starred" label="Starred" />{/if}
              {#if row.unread}<span class="ewe-badge ewe-badge--dot ewe-badge--solid ewe-badge--accent" role="img" aria-label="Unread"></span>{/if}
            </span>
          </span>
        </span>
        <span class="row__actions">
          <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost ewe-iconbtn--sm" title="Archive (e)" aria-label="Archive" onclick={(e) => act(e, () => archiveRow(row))}><Icon name="archive" /></button>
          <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost ewe-iconbtn--sm is-danger" title="Delete (#)" aria-label="Delete" onclick={(e) => act(e, () => deleteRow(row))}><Icon name="trash" /></button>
          <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost ewe-iconbtn--sm" title={row.unread ? "Mark read (u)" : "Mark unread (u)"} aria-label={row.unread ? "Mark read" : "Mark unread"} onclick={(e) => act(e, () => toggleRead(row))}><Icon name={row.unread ? "mailOpen" : "mail"} /></button>
          <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost ewe-iconbtn--sm" class:is-starred={row.starred} title={row.starred ? "Unstar (s)" : "Star (s)"} aria-label={row.starred ? "Unstar" : "Star"} onclick={(e) => act(e, () => toggleStar(row))}><Icon name={row.starred ? "starOff" : "star"} /></button>
        </span>
      </div>
    {:else}
      {#if !app.listReady}
        <div class="listnote"><span class="ewe-spinner ewe-spinner--sm"></span> Reading mail…</div>
      {:else if q}
        <Empty compact icon="search" title="Nothing matches “{q}”" desc="Try another word, or a sender’s name." />
      {:else if app.offline}
        <Empty compact icon="wifiOff" title="Nothing here yet" desc="This folder hasn’t been read while online." />
      {:else if app.sel.folder === "inbox" || view.folder(app.sel.account, app.sel.folder)?.role === "inbox"}
        <Empty compact icon="mailCheck" title="Inbox is empty" desc="New mail shows up here as it arrives.">
          {#if view.senders.length}
            <button type="button" class="ewe-btn ewe-btn--secondary ewe-btn--sm" onclick={() => startCompose()}>Write a message</button>
          {/if}
        </Empty>
      {:else}
        <Empty compact icon="folderOpen" title="Nothing in {view.title}" desc="Messages moved here will be listed." />
      {/if}
    {/each}

    {#if app.cursor}
      <button type="button" class="ewe-btn ewe-btn--ghost ewe-btn--sm list__more" disabled={app.moreBusy} onclick={loadMore}>
        {#if app.moreBusy}<span class="ewe-spinner ewe-spinner--sm"></span> Loading…{:else}Load more{/if}
      </button>
    {/if}
  </div>
</aside>
