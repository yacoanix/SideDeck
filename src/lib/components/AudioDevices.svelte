<script lang="ts">
  import { onMount } from "svelte";
  import { type AudioDevice, listAudioOutputs } from "#lib/api/config.ts";
  import { LIMITS, deviceRows, toggleDevice } from "#lib/editor/model.ts";
  import { t } from "#lib/i18n/index.ts";

  /** The output devices of a sound button, in the order they were ticked. */
  let { devices = $bindable() }: { devices: AudioDevice[] } = $props();

  let connected = $state<AudioDevice[] | null>(null);
  let failed = $state(false);
  const rows = $derived(deviceRows(connected, devices));

  onMount(() => {
    listAudioOutputs()
      .then((list) => (connected = list))
      .catch(() => (failed = true));
  });
</script>

<fieldset>
  <legend>{t("action.audio.devices")}</legend>
  {#each rows as { device, order, offline } (device.id)}
    <label>
      <input
        type="checkbox"
        checked={order > 0}
        disabled={order === 0 && devices.length >= LIMITS.audioDevices}
        onchange={(e) => (devices = toggleDevice(devices, device, e.currentTarget.checked))}
      />
      {#if order > 0 && devices.length > 1}<strong>{order}.</strong>{/if}
      <span>{device.name}</span>
      {#if offline}<em>({t("action.audio.offline")})</em>{/if}
    </label>
  {/each}
  {#if failed}
    <p class="error">{t("action.audio.error")}</p>
  {:else if connected === null}
    <p>{t("action.audio.loading")}</p>
  {:else if connected.length === 0}
    <p>{t("action.audio.none")}</p>
  {/if}
  <p>{t("action.audio.hint")}</p>
</fieldset>

<style>
  fieldset {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.3rem;
    min-width: 0;
    margin: 0;
    padding: 0.5rem 0.6rem;
    border: 1px solid var(--color-border);
    border-radius: 6px;
  }
  legend,
  p {
    color: var(--color-muted);
    font-size: 0.8rem;
  }
  p {
    margin: 0;
  }
  label {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    color: var(--color-text);
    overflow-wrap: anywhere;
  }
  em {
    color: var(--color-muted);
  }
  .error {
    color: var(--color-danger);
  }
</style>
