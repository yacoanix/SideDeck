<script lang="ts">
  import {
    addKey,
    formatCombo,
    isModifier,
    keyNameFromCode,
    removeKey,
  } from "#lib/editor/combo.ts";
  import { t } from "#lib/i18n/index.ts";

  let {
    combo = $bindable(),
    keyNames,
    invalid,
  }: { combo: string[]; keyNames: string[]; invalid: string[] } = $props();

  let recording = $state(false);
  let chosen = $state("");

  function onKeydown(event: KeyboardEvent) {
    if (!recording) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat) return;
    const name = keyNameFromCode(event.code);
    if (!name) return;
    combo = addKey(combo, name);
    // A combo ends with its first non-modifier key.
    if (!isModifier(name)) recording = false;
  }

  function startRecording() {
    combo = [];
    recording = true;
  }

  function addChosen() {
    if (chosen) combo = addKey(combo, chosen);
    chosen = "";
  }
</script>

<svelte:window onkeydowncapture={onKeydown} />

<div class="combo">
  <div class="chips" aria-live="polite">
    {#each combo as name (name)}
      <span class="chip" class:bad={invalid.includes(name)}>
        {name}
        <button
          type="button"
          class="x"
          aria-label={t("combo.remove", { key: name })}
          onclick={() => (combo = removeKey(combo, name))}
        >
          ×
        </button>
      </span>
    {:else}
      <span class="muted">{t("combo.empty")}</span>
    {/each}
  </div>
  {#if combo.length > 0}
    <p class="muted preview">{formatCombo(combo)}</p>
  {/if}
  <div class="row">
    <button
      type="button"
      class:active={recording}
      onclick={() => (recording ? (recording = false) : startRecording())}
    >
      {recording ? t("combo.stop") : t("combo.record")}
    </button>
    <select bind:value={chosen} aria-label={t("combo.pick")}>
      <option value="">{t("combo.pick")}</option>
      {#each keyNames as name (name)}
        <option value={name}>{name}</option>
      {/each}
    </select>
    <button type="button" onclick={addChosen} disabled={!chosen}>{t("combo.add")}</button>
    <button type="button" onclick={() => (combo = [])} disabled={combo.length === 0}>
      {t("combo.clear")}
    </button>
  </div>
  {#if recording}<p class="muted">{t("combo.recording")}</p>{/if}
  <p class="muted small">{t("combo.winHint")}</p>
</div>

<style>
  .combo {
    display: grid;
    gap: 0.4rem;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
    min-height: 1.9rem;
    align-items: center;
  }
  .chip {
    background: var(--color-bg);
    border: 1px solid var(--color-border);
    border-radius: 4px;
    padding: 0.15rem 0.2rem 0.15rem 0.5rem;
    font-family: var(--font-mono);
  }
  .chip.bad {
    border-color: var(--color-danger);
    color: var(--color-danger);
  }
  .x {
    border: none;
    padding: 0 0.35rem;
    background: transparent;
  }
  .row {
    display: flex;
    gap: 0.4rem;
    flex-wrap: wrap;
  }
  .preview,
  .small {
    margin: 0;
  }
  .small {
    font-size: 0.8rem;
  }
</style>
