<script lang="ts">
  import "#lib/theme.css";
  import "#lib/editor.css";
  import { onMount } from "svelte";
  import { locale } from "#lib/i18n/index.ts";

  let { children } = $props();

  // app.html is static: tell assistive tech and the spell checker the language actually shown.
  onMount(() => {
    document.documentElement.lang = locale;
  });
</script>

{@render children()}
