<script lang="ts">
  import { t } from "#lib/i18n/index.ts";
  import { update } from "#lib/update.svelte.ts";
</script>

{#if update.phase === "downloading" && update.percent !== null}
  <span>{t("update.downloading", { percent: update.percent })}</span>
  <progress max="100" value={update.percent}></progress>
{:else if update.phase === "downloading"}
  <span>{t("update.downloadingUnknown")}</span>
{:else}
  <span>{t("update.installing")}</span>
{/if}

<style>
  progress {
    accent-color: var(--color-accent);
  }
</style>
