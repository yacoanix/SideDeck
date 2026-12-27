<script lang="ts">
  import { tick } from "svelte";
  import SettingRow from "#lib/components/settings/SettingRow.svelte";
  import UpdateProgress from "#lib/components/UpdateProgress.svelte";
  import type { Note } from "#lib/editor/config-store.svelte.ts";
  import { t } from "#lib/i18n/index.ts";
  import {
    checkNow,
    installNow,
    isInstalling,
    UPDATE_SECTION_ID,
    update,
    updateNotice,
  } from "#lib/update.svelte.ts";

  let {
    checkUpdates,
    note,
    onchange,
  }: { checkUpdates: boolean; note?: Note; onchange: (on: boolean) => void } = $props();

  const notice = $derived(updateNotice());
  let feedback = $state<HTMLElement>();

  /** Runs what a button asked for and keeps its outcome in sight. */
  async function act(action: () => Promise<void>) {
    await action();
    await tick();
    feedback?.scrollIntoView({ block: "nearest" });
  }
</script>

<div class="card status" id={UPDATE_SECTION_ID} tabindex="-1">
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
</div>

<div class="card">
  <SettingRow title={t("update.auto")} hint={t("update.auto.hint")} for="check-updates" {note}>
    <input
      id="check-updates"
      class="switch"
      type="checkbox"
      role="switch"
      checked={checkUpdates}
      onchange={(e) => onchange(e.currentTarget.checked)}
    />
  </SettingRow>
</div>

<style>
  .status {
    padding-top: 0.8rem;
    padding-bottom: 1rem;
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
</style>
