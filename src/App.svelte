<script>
  import { onMount } from "svelte";
  import * as api from "./lib/api.js";
  import { watchTheme } from "./lib/theme.js";
  import Toasts from "./lib/components/Toasts.svelte";
  import Empty from "./lib/components/ui/Empty.svelte";

  // The look, live (lib/theme.js): `ewe-theme show` at start, on focus, and
  // whenever the DE's user-theme.json changes — its whole content is the key.
  const themeKey = async () => JSON.stringify((await api.dePrefs()) ?? null);

  onMount(() => watchTheme(themeKey, 4000));
</script>

<div class="ewe-appwin">
  <main class="ewe-appwin__pane">
    <Empty icon="info" title="ewe Mail" desc="The window is being built." />
  </main>
</div>
<Toasts />
