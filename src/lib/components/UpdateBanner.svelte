<script lang="ts">
  import { onMount } from "svelte";
  import { t } from "#lib/i18n/index.ts";
  import UpdateProgress from "#lib/components/UpdateProgress.svelte";
  import { installNow, isInstalling, later, update, watchUpdates } from "#lib/update.svelte.ts";

  // In the update section the install button lives next to the check button: the banner is not
  // shown there, so that there are never two of them in view. Elsewhere in the settings it only
  // leads to that section.
  let {
    inSettings,
    inSection,
    onshow,
  }: { inSettings: boolean; inSection: boolean; onshow: () => void } = $props();

  onMount(watchUpdates);

  const busy = $derived(isInstalling());
  const offered = $derived(
    update.status && !update.status.dismissed ? update.status.version : null,
  );
</script>

{#if (busy || offered) && !inSection}
  <div class="banner" role="status">
    {#if busy}
      <UpdateProgress />
    {:else}
      <span>{t("update.available", { version: offered ?? "" })}</span>
      {#if !inSettings}
        <span class="muted">{t("update.needsAdmin")}</span>
        {#if update.declined}<span class="muted">{t("update.declined")}</span>{/if}
        {#if update.installError}
          <span class="error">{t("update.installFailed", { message: update.installError })}</span>
        {/if}
      {/if}
      <span class="actions">
        {#if !inSettings}
          <button type="button" class="primary" onclick={() => void installNow()}>
            {t("update.install")}
          </button>
        {/if}
        <button type="button" class:primary={inSettings} onclick={onshow}>
          {t("update.show")}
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
    margin-bottom: 0.8rem;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-left: auto;
  }
  .error {
    overflow-wrap: anywhere;
  }
</style>
