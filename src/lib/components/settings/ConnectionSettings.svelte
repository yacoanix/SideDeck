<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { getStatus, type Status } from "#lib/api/status.ts";
  import type { ConfigStore } from "#lib/editor/config-store.svelte.ts";
  import { t } from "#lib/i18n/index.ts";
  import SettingRow from "./SettingRow.svelte";

  let { store }: { store: ConfigStore } = $props();
  const view = $derived(store.view!);

  let status = $state<Status | null>(null);

  async function refresh() {
    try {
      status = await getStatus();
    } catch {
      // The devices tab reports connection problems; this section keeps its last state.
    }
  }

  const usb = $derived.by(() => {
    if (!status) return null;
    if (!status.adbAvailable) return { key: "settings.usb.noAdb", warn: true } as const;
    const devices = status.adbDevices;
    if (devices.some((d) => d.state === "device" && d.reversed)) {
      return { key: "settings.usb.connected", warn: false } as const;
    }
    if (devices.some((d) => d.state === "unauthorized")) {
      return { key: "settings.usb.unauthorized", warn: true } as const;
    }
    if (devices.some((d) => d.state === "device")) {
      return { key: "settings.usb.plugged", warn: false } as const;
    }
    return { key: "settings.usb.none", warn: false } as const;
  });

  // A change on the PC shows without waiting for the next poll.
  $effect(() => {
    void store.saved;
    untrack(() => void refresh());
  });

  onMount(() => {
    const timer = setInterval(() => void refresh(), 3000);
    return () => clearInterval(timer);
  });
</script>

<div class="card">
  <h3 class="title">{t("settings.usb")}</h3>
  <p class="hint" class:warn={usb?.warn} role="status">{usb ? t(usb.key) : ""}</p>
  <SettingRow
    title={t("settings.adbAutoReverse")}
    hint={t("settings.adbAutoReverse.hint")}
    for="adb-reverse"
    note={store.notes.adbAutoReverse}
  >
    <input
      id="adb-reverse"
      class="switch"
      type="checkbox"
      role="switch"
      checked={view.adbAutoReverse}
      onchange={(e) => store.change("adbAutoReverse", { adbAutoReverse: e.currentTarget.checked })}
    />
  </SettingRow>
  <SettingRow
    title={t("settings.adbAutoOpen")}
    hint={t("settings.adbAutoOpen.hint")}
    for="adb-open"
    note={store.notes.adbAutoOpen}
  >
    <input
      id="adb-open"
      class="switch"
      type="checkbox"
      role="switch"
      disabled={!view.adbAutoReverse}
      checked={view.adbAutoOpen}
      onchange={(e) => store.change("adbAutoOpen", { adbAutoOpen: e.currentTarget.checked })}
    />
  </SettingRow>
</div>

<div class="card">
  <h3 class="title">{t("settings.wifi")}</h3>
  <SettingRow
    title={t("settings.wifi.enable")}
    hint={t("settings.wifi.hint")}
    for="wifi"
    note={store.notes.wifi}
  >
    <input
      id="wifi"
      class="switch"
      type="checkbox"
      role="switch"
      checked={view.lanEnabled}
      onchange={(e) => store.change("wifi", { lanEnabled: e.currentTarget.checked })}
    />
  </SettingRow>
  {#if view.lanEnabled}
    <div class="state" role="status">
      {#if status?.lan.error}
        <p class="error">{t("settings.wifi.failed", { message: status.lan.error })}</p>
      {:else if status?.lan.listening.length}
        <p class="ready">{t("settings.wifi.ready")}</p>
      {:else if status?.lan.noPrivateNetwork}
        <p class="warn">{t("settings.wifi.noPrivate")}</p>
      {:else}
        <p class="hint">{t("settings.wifi.starting")}</p>
      {/if}
    </div>
    <SettingRow
      title={t("settings.wifi.discovery")}
      hint={t("settings.wifi.discovery.hint")}
      for="discovery"
      note={store.notes.discovery}
    >
      <input
        id="discovery"
        class="switch"
        type="checkbox"
        role="switch"
        checked={view.discovery}
        onchange={(e) => store.change("discovery", { discovery: e.currentTarget.checked })}
      />
    </SettingRow>
    <p class="hint">{t("settings.wifi.wake")}</p>
  {/if}
</div>

<details class="card">
  <summary>{t("settings.details")}</summary>
  <p class="hint">{t("settings.port", { port: view.port })}</p>
  <p class="hint">{t("settings.wifi.port", { port: status?.lanPort || view.lanPort })}</p>
  {#if view.lanEnabled}
    {#if status?.lan.listening.length}
      <p class="hint">
        {t("settings.wifi.listening", { addresses: status.lan.listening.join(", ") })}
      </p>
    {/if}
    {#if status?.lan.fingerprint}
      <p class="hint">{t("settings.wifi.fingerprint")}</p>
      <p><code class="fp">{status.lan.fingerprint}</code></p>
    {/if}
  {/if}
  <p class="hint">{t("settings.wifi.firewall")}</p>
</details>

<style>
  .title {
    padding-top: 0.6rem;
    margin-bottom: 0.2rem;
  }
  details p {
    margin: 0 0 0.6rem;
  }
  .state p {
    margin: 0 0 0.6rem;
    overflow-wrap: anywhere;
  }
  .ready {
    color: var(--color-accent);
  }
  .fp {
    font-family: var(--font-mono);
    word-spacing: 0.4em;
    overflow-wrap: anywhere;
  }
</style>
