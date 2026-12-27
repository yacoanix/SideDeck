<script lang="ts">
  import type { Note } from "#lib/editor/config-store.svelte.ts";
  import { t } from "#lib/i18n/index.ts";

  let { note }: { note: Note | undefined } = $props();
</script>

<!-- Always present, so that screen readers hear what appears in it. -->
<span class="note" aria-live="polite">
  {#if note?.error != null}
    <span class="error">{t("settings.saveFailed", { message: note.error })}</span>
  {:else if note}
    <span class="ok">✓ {t("editor.saved")}</span>
  {/if}
</span>

<style>
  .note {
    font-size: 0.85rem;
    overflow-wrap: anywhere;
  }
  .ok {
    color: var(--color-accent);
  }
  .error {
    color: var(--color-danger);
  }
</style>
