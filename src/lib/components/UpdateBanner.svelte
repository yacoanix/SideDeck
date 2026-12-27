<script lang="ts">
  import { onMount } from "svelte";
  import { t } from "#lib/i18n/index.ts";
  import UpdateProgress from "#lib/components/UpdateProgress.svelte";
  import {
    installNow,
    isInstalling,
    later,
    UPDATE_SECTION_ID,
    update,
    watchUpdates,
  } from "#lib/update.svelte.ts";

  // In the settings the install button lives next to the check button: the banner only leads
  // there, so that there are never two of them in view.
  let { inSettings }: { inSettings: boolean } = $props();

  onMount(watchUpdates);

  function showSection() {
    const section = document.getElementById(UPDATE_SECTION_ID);
    section?.scrollIntoView({ block: "end" });
    section?.focus({ preventScroll: true });
  }

  const busy = $derived(isInstalling());
  const offered = $derived(
    update.status && !update.status.dismissed ? update.status.version : null,
  );
</script>

{#if busy || offered}
  <!-- In the settings their own live region announces the changes. -->
  <div class="banner" role={inSettings ? undefined : "status"}>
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
        {#if inSettings}
          <button type="button" class="primary" onclick={showSection}>{t("update.show")}</button>
        {:else}
          <button type="button" class="primary" onclick={() => void installNow()}>
            {t("update.install")}
          </button>
        {/if}
        <button type="button" onclick={() => void later()}>{t("update.later")}</button>
      </span>
    {/if}
  </div>
{/if}

<style>
  .banner {
    /* Stays in sight however far the page is scrolled. */
    position: sticky;
    top: 0.5rem;
    z-index: 10;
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
  .error {
    overflow-wrap: anywhere;
  }
</style>
