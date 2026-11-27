<script>
  /**
   * To, Cc, Bcc: a chips field (design/system/components/TextField, chips
   * variant, with the Combobox's suggestion list). Type a name or an
   * address; people seen in mail answer as you type (`suggest`). Enter, Tab,
   * a comma or a space after a complete address makes a chip; Backspace on
   * an empty field takes the last chip back into words.
   */
  import * as api from "../api.js";
  import Icon from "./ui/Icon.svelte";
  import Avatar from "./Avatar.svelte";
  import { parseAddresses, formatPerson, fullName, emailKey } from "../mail.js";

  let { label = "To", people = $bindable([]), placeholder = "", autofocus = false, changed = () => {} } = $props();

  let text = $state("");
  let field = $state(null);
  let options = $state([]);
  let at = $state(0);
  let open = $state(false);
  let seq = 0;
  let timer = null;
  const id = `addr-${Math.random().toString(36).slice(2, 8)}`;

  const has = (email) => people.some((p) => emailKey(p.email) === emailKey(email));

  function add(list) {
    const fresh = list.filter((p) => p && p.email && !has(p.email));
    if (fresh.length) {
      people = [...people, ...fresh];
      changed();
    }
  }
  /** turn what is typed into chips; true when something was made of it */
  function commit() {
    const list = parseAddresses(text);
    if (!list.length) return false;
    add(list);
    text = "";
    options = [];
    open = false;
    return true;
  }
  function remove(i) {
    people = people.filter((_, n) => n !== i);
    changed();
  }
  function pick(p) {
    add([p]);
    text = "";
    options = [];
    open = false;
    field?.focus();
  }

  function onInput() {
    // a comma ends an address
    if (/[,;]$/.test(text) && parseAddresses(text).length) {
      commit();
      return;
    }
    const q = text.trim();
    clearTimeout(timer);
    if (!q) {
      options = [];
      open = false;
      return;
    }
    const mine = ++seq;
    timer = setTimeout(async () => {
      try {
        const list = await api.suggest(q);
        if (mine !== seq) return;
        options = (list || []).filter((p) => !has(p.email));
        at = 0;
        open = options.length > 0;
      } catch {
        options = [];
        open = false;
      }
    }, 120);
  }

  function onKey(e) {
    if (e.key === "ArrowDown" && open) {
      e.preventDefault();
      at = (at + 1) % options.length;
    } else if (e.key === "ArrowUp" && open) {
      e.preventDefault();
      at = (at - 1 + options.length) % options.length;
    } else if (e.key === "Enter") {
      if (e.ctrlKey) return; // Ctrl+Enter sends
      if (open && options[at]) {
        e.preventDefault();
        pick(options[at]);
      } else if (text.trim()) {
        e.preventDefault();
        commit(); // half a word stays in the box
      }
    } else if (e.key === "Tab") {
      if (text.trim() && commit()) e.preventDefault();
      else open = false;
    } else if (e.key === "Escape" && (open || text)) {
      e.preventDefault();
      e.stopPropagation();
      open = false;
      text = "";
    } else if (e.key === "Backspace" && !text && people.length) {
      e.preventDefault();
      const last = people[people.length - 1];
      people = people.slice(0, -1);
      text = formatPerson(last);
      changed();
    } else if (e.key === " " && /\S+@\S+\.\S+$/.test(text.trim()) && !text.includes("<")) {
      e.preventDefault();
      commit();
    }
  }
  function onBlur() {
    // a complete address left in the box becomes a chip; half a word stays
    setTimeout(() => {
      open = false;
      if (parseAddresses(text).length) commit();
    }, 120);
  }

  $effect(() => {
    if (autofocus && field) field.focus();
  });
</script>

<div class="addr">
  <label class="addr__label" for={id}>{label}</label>
  <div class="ewe-input ewe-input--chips addr__field" role="group" aria-label={label}>
    {#each people as p, i (p.email + i)}
      <span class="ewe-tag ewe-tag--removable" title={formatPerson(p)}>
        {fullName(p)}
        <button type="button" class="ewe-tag__remove" aria-label="Remove {fullName(p)}" onclick={() => remove(i)}><Icon name="x" /></button>
      </span>
    {/each}
    <input
      bind:this={field}
      bind:value={text}
      {id}
      class="ewe-input__text"
      type="text"
      autocomplete="off"
      spellcheck="false"
      placeholder={people.length ? "" : placeholder}
      role="combobox"
      aria-expanded={open}
      aria-controls="{id}-list"
      aria-activedescendant={open ? `${id}-${at}` : undefined}
      aria-autocomplete="list"
      oninput={onInput}
      onkeydown={onKey}
      onblur={onBlur}
      onfocus={() => (open = options.length > 0)}
    />
  </div>
  {#if open}
    <div class="ewe-menu addr__menu" id="{id}-list" role="listbox" aria-label="People">
      {#each options as p, i (p.email)}
        <button
          type="button"
          id="{id}-{i}"
          role="option"
          aria-selected={at === i}
          class="ewe-menu__item addr__option"
          class:is-hover={at === i}
          onpointermove={() => (at = i)}
          onmousedown={(e) => e.preventDefault()}
          onclick={() => pick(p)}
        >
          <Avatar person={p} size="xs" />
          <span class="addr__name">{fullName(p)}</span>
          {#if p.name}<span class="ewe-menu__meta">{p.email}</span>{/if}
        </button>
      {/each}
    </div>
  {/if}
</div>
