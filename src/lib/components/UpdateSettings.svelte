<script lang="ts">
  import { t } from "#lib/i18n/index.ts";
  import { checkNow, update } from "#lib/update.svelte.ts";

  let { checkUpdates = $bindable() }: { checkUpdates: boolean } = $props();
</script>

<fieldset>
  <legend>{t("update.title")}</legend>
  {#if update.status}
    <p>{t("update.version", { version: update.status.currentVersion })}</p>
  {/if}
  <button type="button" disabled={update.phase !== "idle"} onclick={() => void checkNow()}>
    {update.phase === "checking" ? t("update.checking") : t("update.check")}
  </button>
  {#if update.checkError}
    <p class="error">{t("update.failed", { message: update.checkError })}</p>
  {:else if update.checked === "unavailable"}
    <p class="muted">{t("update.unavailable")}</p>
  {:else if update.checked === "upToDate"}
    <p class="muted">{t("update.upToDate")}</p>
  {:else if update.checked === "available" && update.status?.version}
    <p class="muted">{t("update.available", { version: update.status.version })}</p>
  {/if}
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
  label {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    padding: 0.6rem 0 0;
  }
</style>
