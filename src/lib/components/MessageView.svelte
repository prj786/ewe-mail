<script>
  /**
   * One message in the thread: the avatar, who wrote, when, to/cc on demand,
   * the body (HTML in its sandboxed frame, or text in a pre-wrap block), the
   * attachments as chips. Collapsed, it is one line: who, a glance of the
   * text, the time.
   */
  import Icon from "./ui/Icon.svelte";
  import Menu from "./ui/Menu.svelte";
  import Avatar from "./Avatar.svelte";
  import HtmlBody from "./HtmlBody.svelte";
  import {
    app, view, toggleExpanded, replyTo, markMessage, showPictures, trustSender, openAttachment, saveAttachment, openLink, composeMailto
  } from "../state.svelte.js";
  import { when, fullDate, fullName, formatPerson, fileSize, fileIcon, linkify, parseMailto } from "../mail.js";

  let { message, expanded = true, last = false } = $props();

  let details = $state(false);
  const m = $derived(message);
  const mine = $derived(view.isMine(m.from?.email));
  const pictures = $derived(view.picturesAllowed(m));
  const hidden = $derived(!!m.html && m.remote && !pictures);
  const list = (people) => (people || []).map((p) => (view.isMine(p.email) ? "me" : fullName(p))).join(", ");
  const files = $derived((m.attachments || []).filter((a) => !a.inline));

  // List-Unsubscribe: a mailto: becomes a message to send, a link opens outside
  const unsub = () => (/^mailto:/i.test(m.unsubscribe) ? composeMailto(parseMailto(m.unsubscribe)) : openLink(m.unsubscribe));
  const items = $derived([
    { label: "Reply all", icon: "replyAll", run: () => replyTo(m, "replyAll") },
    { label: "Forward", icon: "forward", run: () => replyTo(m, "forward") },
    { divider: true },
    { label: m.starred ? "Unstar" : "Star", icon: m.starred ? "starOff" : "star", run: () => markMessage(m, m.starred ? "unstar" : "star") },
    { label: m.unread ? "Mark read" : "Mark unread", icon: m.unread ? "mailOpen" : "mail", run: () => markMessage(m, m.unread ? "read" : "unread") },
    ...(m.unsubscribe ? [{ divider: true }, { label: "Unsubscribe", icon: "mailX", run: unsub }] : [])
  ]);
</script>

<article class="message" class:is-open={expanded} class:is-last={last} aria-label={`From ${fullName(m.from)}`}>
  <!-- the newest message stays open; the others fold and unfold on their header (a button then) -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <header
    class="message__head"
    class:is-clickable={!last}
    role={last ? undefined : "button"}
    tabindex={last ? undefined : 0}
    aria-expanded={last ? undefined : expanded}
    onclick={() => !last && toggleExpanded(m)}
    onkeydown={(e) => !last && (e.key === "Enter" || e.key === " ") && e.target === e.currentTarget && (e.preventDefault(), toggleExpanded(m))}
  >
    <Avatar person={m.from} />
    <div class="message__who">
      <div class="message__line">
        <span class="message__from" class:is-strong={m.unread}>{mine ? "me" : fullName(m.from)}</span>
        {#if expanded}<span class="message__email">&lt;{m.from?.email}&gt;</span>{/if}
        <span class="message__time" title={fullDate(m.date)}>{expanded ? fullDate(m.date) : when(m.date, app.now)}</span>
      </div>
      {#if expanded}
        <button type="button" class="message__to" onclick={(e) => (e.stopPropagation(), (details = !details))} aria-expanded={details}>
          to {list(m.to) || "me"}{#if m.cc?.length}, cc {list(m.cc)}{/if}
          <Icon name={details ? "chevronUp" : "caretDown"} size="xs" />
        </button>
      {:else}
        <span class="message__glance">{(m.text || "").replace(/\s+/g, " ").trim().slice(0, 160)}</span>
      {/if}
    </div>
    {#if expanded}
      <span class="message__actions">
        {#if m.starred}<Icon name="star" size="sm" class="is-starred" label="Starred" />{/if}
        <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost ewe-iconbtn--sm" title="Reply (r)" aria-label="Reply" onclick={(e) => (e.stopPropagation(), replyTo(m, "reply"))}><Icon name="reply" /></button>
        <Menu label="More" {items} />
      </span>
    {:else}
      <span class="message__marks">
        {#if files.length}<Icon name="paperclip" size="sm" />{/if}
        {#if m.starred}<Icon name="star" size="sm" class="is-starred" label="Starred" />{/if}
      </span>
    {/if}
  </header>

  {#if expanded}
    {#if details}
      <dl class="message__details">
        <dt>From</dt><dd>{formatPerson(m.from)}</dd>
        <dt>To</dt><dd>{(m.to || []).map(formatPerson).join(", ") || "—"}</dd>
        {#if m.cc?.length}<dt>Cc</dt><dd>{m.cc.map(formatPerson).join(", ")}</dd>{/if}
        {#if m.bcc?.length}<dt>Bcc</dt><dd>{m.bcc.map(formatPerson).join(", ")}</dd>{/if}
        {#if m.reply_to?.length}<dt>Reply to</dt><dd>{m.reply_to.map(formatPerson).join(", ")}</dd>{/if}
        <dt>Date</dt><dd>{fullDate(m.date)}</dd>
        <dt>Subject</dt><dd>{m.subject || "(no subject)"}</dd>
      </dl>
    {/if}

    {#if hidden}
      <div class="ewe-alert pictures" role="status">
        <Icon name="imageOff" />
        <div class="ewe-alert__body">
          <span class="ewe-alert__title">Pictures are hidden</span>
          <span class="ewe-alert__desc">This message asks for pictures from the web. Loading them tells the sender you opened it.</span>
        </div>
        <div class="pictures__actions">
          <button type="button" class="ewe-btn ewe-btn--secondary ewe-btn--sm" onclick={() => showPictures(m)}>Show</button>
          <button type="button" class="ewe-btn ewe-btn--ghost ewe-btn--sm" onclick={() => trustSender(m)}>Always for {fullName(m.from)}</button>
        </div>
      </div>
    {/if}

    <div class="message__body">
      {#if m.html}
        <HtmlBody html={m.html} {pictures} {openLink} mailto={composeMailto} />
      {:else}
        <pre class="message__text">{#each linkify(m.text || "") as p}{#if p.url}<a class="message__link" href={p.url} onclick={(e) => (e.preventDefault(), openLink(p.url))}>{p.text}</a>{:else}{p.text}{/if}{/each}</pre>
      {/if}
    </div>

    {#if files.length}
      <div class="message__files" aria-label="Attachments">
        {#each files as a (a.index)}
          <div class="ewe-file">
            <Icon name={fileIcon(a.mime, a.name)} />
            <div class="ewe-file__body">
              <span class="ewe-file__name" title={a.name}>{a.name}</span>
              <span class="ewe-file__meta">{fileSize(a.size)}</span>
            </div>
            <button type="button" class="ewe-btn ewe-btn--ghost ewe-btn--sm" onclick={() => openAttachment(m, a)}>Open</button>
            <button type="button" class="ewe-iconbtn ewe-iconbtn--ghost ewe-iconbtn--sm" title="Save…" aria-label="Save {a.name}" onclick={() => saveAttachment(m, a)}><Icon name="download" /></button>
          </div>
        {/each}
      </div>
    {/if}
  {/if}
</article>
