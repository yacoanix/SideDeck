<script lang="ts">
  import { tick } from "svelte";
  import UpdateProgress from "#lib/components/UpdateProgress.svelte";
  import { t } from "#lib/i18n/index.ts";
  import {
    checkNow,
    installNow,
    isInstalling,
    UPDATE_SECTION_ID,
    update,
    updateNotice,
  } from "#lib/update.svelte.ts";

  let { checkUpdates = $bindable() }: { checkUpdates: boolean } = $props();

  const notice = $derived(updateNotice());
  let feedback = $state<HTMLElement>();

  /** Runs what a button asked for and keeps its outcome in sight. */
  async function act(action: () => Promise<void>) {
    await action();
    await tick();
    feedback?.scrollIntoView({ block: "nearest" });
  }
</script>

<fieldset id={UPDATE_SECTION_ID} tabindex="-1">
  <legend>{t("update.title")}</legend>
  {#if update.status}
    <p>{t("update.version", { version: update.status.currentVersion })}</p>
  {/if}
  <button
    type="button"
    disabled={update.phase !== "idle" || isInstalling()}
    onclick={() => void act(checkNow)}
  >
    {update.phase === "checking" ? t("update.checking") : t("update.check")}
  </button>
  <div class="feedback" aria-live="polite" bind:this={feedback}>
    {#if update.checkError}
      <p class="error">{t("update.failed", { message: update.checkError })}</p>
    {/if}
    {#if update.installError}
      <p class="error">{t("update.installFailed", { message: update.installError })}</p>
    {/if}
    {#if notice === "installing"}
      <p class="row"><UpdateProgress /></p>
    {:else if notice === "available"}
      <p class="row">
        <strong>{t("update.available", { version: update.status?.version ?? "" })}</strong>
        <button type="button" class="primary" onclick={() => void act(installNow)}>
          {t("update.install")}
        </button>
        <span class="muted">{t("update.needsAdmin")}</span>
      </p>
      {#if update.declined}<p class="muted">{t("update.declined")}</p>{/if}
    {:else if notice === "upToDate"}
      <p class="muted">{t("update.upToDate")}</p>
    {:else if notice === "unavailable"}
      <p class="muted">{t("update.unavailable")}</p>
    {/if}
  </div>
  <label>
    <input type="checkbox" bind:checked={checkUpdates} />
    {t("update.auto")}
  </label>
  <p class="muted">{t("update.auto.hint")}</p>
</fieldset>

<style>
  fieldset {
    border: 1px solid var(--color-border);
    border-radius: 8px;
    margin: 0 0 1rem;
  }
  legend {
    color: var(--color-accent);
    padding: 0 0.4rem;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.4rem 1rem;
  }
  .error {
    overflow-wrap: anywhere;
  }
  label {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    padding: 0.6rem 0 0;
  }
</style>
