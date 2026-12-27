<script lang="ts">
  import { onMount } from "svelte";
  import { t } from "#lib/i18n/index.ts";
  import { installNow, later, update, watchUpdates } from "#lib/update.svelte.ts";

  onMount(watchUpdates);

  const busy = $derived(
    update.phase === "downloading" || update.phase === "installing" || !!update.status?.installing,
  );
  const offered = $derived(
    update.status && !update.status.dismissed ? update.status.version : null,
  );
</script>

{#if busy || offered}
  <div class="banner" role="status">
    {#if busy}
      {#if update.phase === "downloading" && update.percent !== null}
        <span>{t("update.downloading", { percent: update.percent })}</span>
        <progress max="100" value={update.percent}></progress>
      {:else if update.phase === "downloading"}
        <span>{t("update.downloadingUnknown")}</span>
      {:else}
        <span>{t("update.installing")}</span>
      {/if}
    {:else}
      <span>{t("update.available", { version: offered ?? "" })}</span>
      <span class="muted">{t("update.needsAdmin")}</span>
      {#if update.declined}<span class="muted">{t("update.declined")}</span>{/if}
      {#if update.installError}
        <span class="error">{t("update.installFailed", { message: update.installError })}</span>
      {/if}
      <span class="actions">
        <button type="button" class="primary" onclick={() => void installNow()}>
          {t("update.install")}
        </button>
        <button type="button" onclick={() => void later()}>{t("update.later")}</button>
      </span>
    {/if}
  </div>
{/if}

<style>
  .banner {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.4rem 1rem;
    border: 1px solid var(--color-accent);
    border-radius: 8px;
    background: var(--color-surface);
    padding: 0.5rem 1rem;
    margin-bottom: 1rem;
  }
  .actions {
    display: flex;
    gap: 0.5rem;
    margin-left: auto;
  }
  progress {
    accent-color: var(--color-accent);
  }
  .error {
    overflow-wrap: anywhere;
  }
</style>
