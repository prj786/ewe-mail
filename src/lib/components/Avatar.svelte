<script>
  /**
   * Who this is (design/system/components/Avatar): the person's initials,
   * else the first letter of their address, else a person. Mail has no
   * photos to show, so the letters are the face.
   */
  import Icon from "./ui/Icon.svelte";
  import { initials } from "../mail.js";

  let { person = null, size = "", group = false } = $props();
  const letters = $derived(group ? "" : initials(person?.name, person?.email));
</script>

<span class="ewe-avatar {size ? `ewe-avatar--${size}` : ''} {letters ? '' : 'ewe-avatar--neutral'}" aria-hidden="true">
  {#if group}
    <Icon name="users" />
  {:else if letters}
    {letters}
  {:else}
    <Icon name="user" />
  {/if}
</span>
