<script lang="ts">
  import { onMount } from "svelte";
  import { getStatus, type Sources } from "#lib/api/status.ts";
  import type { ConfigStore } from "#lib/editor/config-store.svelte.ts";
  import { validPort } from "#lib/editor/model.ts";
  import { t } from "#lib/i18n/index.ts";
  import SettingRow from "./SettingRow.svelte";

  let { store }: { store: ConfigStore } = $props();
  const view = $derived(store.view!);
  const PORT_DELAY = 800;

  let sources = $state<Sources | null>(null);
  // Open on arrival only when something inside is wrong; afterwards the user decides.
  let open = $state(initiallyOpen());
  /** What is typed in the port field while it differs from the stored port. */
  let typed = $state<number | null | undefined>(undefined);
  const port = $derived(typed === undefined ? view.sensors.lhmPort : typed);
  const portBad = $derived(typed !== undefined && !validPort(typed ?? 0));

  function initiallyOpen() {
    const failed = ["lhmEnabled", "lhmPort", "afterburner"].some((key) => store.notes[key]?.error);
    return failed || !validPort(store.view!.sensors.lhmPort);
  }

  function typePort(input: HTMLInputElement) {
    const value = Number.isNaN(input.valueAsNumber) ? null : input.valueAsNumber;
    typed = value;
    if (validPort(value ?? 0)) {
      store.change("lhmPort", { sensors: { lhmPort: value! } }, PORT_DELAY);
    } else {
      // Never sent: the stored port stays.
      store.cancel("lhmPort");
    }
  }

  async function commitPort() {
    if (portBad) return;
    await store.flush();
    typed = undefined;
  }

  const found = (ok: boolean) => (ok ? t("settings.sensors.found") : t("settings.sensors.missing"));

  async function refresh() {
    try {
      sources = (await getStatus()).sources;
    } catch {
      // The devices tab reports connection problems.
    }
  }

  onMount(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), 3000);
    return () => clearInterval(timer);
  });
</script>

<p class="lead">{t("settings.sensors.native")}</p>

<details class="card" bind:open>
  <summary>{t("settings.sensors.advanced")}</summary>
  <p class="hint">{t("settings.sensors.hint")}</p>
  <SettingRow
    title={t("settings.sensors.lhm")}
    hint={view.sensors.lhmEnabled && sources ? found(sources.lhm) : t("settings.sensors.lhm.hint")}
    for="lhm"
    note={store.notes.lhmEnabled}
  >
    <input
      id="lhm"
      class="switch"
      type="checkbox"
      role="switch"
      checked={view.sensors.lhmEnabled}
      onchange={(e) =>
        store.change("lhmEnabled", { sensors: { lhmEnabled: e.currentTarget.checked } })}
    />
  </SettingRow>
  {#if view.sensors.lhmEnabled}
    <SettingRow
      title={t("settings.sensors.lhmPort")}
      hint={t("settings.sensors.lhmPort.hint")}
      for="lhm-port"
      note={store.notes.lhmPort}
    >
      {#if portBad}<span class="error" role="alert">{t("error.port.invalid")}</span>{/if}
      <input
        id="lhm-port"
        class="port"
        type="number"
        min="1"
        max="65535"
        value={port}
        aria-invalid={portBad}
        oninput={(e) => typePort(e.currentTarget)}
        onchange={() => void commitPort()}
      />
    </SettingRow>
  {/if}
  <SettingRow
    title={t("settings.sensors.afterburner")}
    hint={view.sensors.afterburnerEnabled && sources
      ? found(sources.afterburner)
      : t("settings.sensors.afterburner.hint")}
    for="afterburner"
    note={store.notes.afterburner}
  >
    <input
      id="afterburner"
      class="switch"
      type="checkbox"
      role="switch"
      checked={view.sensors.afterburnerEnabled}
      onchange={(e) =>
        store.change("afterburner", {
          sensors: { afterburnerEnabled: e.currentTarget.checked },
        })}
    />
  </SettingRow>
</details>

<style>
  .lead {
    margin: 0 0 1rem;
  }
  .port {
    width: 6rem;
  }
  .port[aria-invalid="true"] {
    border-color: var(--color-danger) !important;
  }
  .error {
    font-size: 0.85rem;
  }
</style>
