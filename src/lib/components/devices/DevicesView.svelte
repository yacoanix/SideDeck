<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { type DeviceInfo, listDevices } from "#lib/api/config.ts";
  import { errorMessage, getStatus, type Status } from "#lib/api/status.ts";
  import { deviceAlerts, hasNamesake, sortDevices, unused } from "#lib/devices.ts";
  import { t } from "#lib/i18n/index.ts";
  import Alerts from "./Alerts.svelte";
  import DeviceCard from "./DeviceCard.svelte";
  import PairingView from "./PairingView.svelte";
  import TechnicalDetails from "./TechnicalDetails.svelte";

  let {
    usbWanted,
    wanted = $bindable(),
    onconnection,
  }: {
    usbWanted: boolean;
    /** A pairing code was asked for from outside (the tray). */
    wanted: boolean;
    onconnection: () => void;
  } = $props();

  let devices = $state<DeviceInfo[] | null>(null);
  let status = $state<Status | null>(null);
  let error = $state("");
  let pairing = $state(false);
  /** Changes to start the pairing view over, with a new code. */
  let run = $state(0);
  let now = $state(Math.floor(Date.now() / 1000));
  let removed = $state("");
  let addButton = $state<HTMLButtonElement>();
  let heading = $state<HTMLHeadingElement>();

  const sorted = $derived(sortDevices(devices ?? []));
  const alerts = $derived(status ? deviceAlerts(status, usbWanted) : []);
  const twins = $derived(sorted.some((d) => hasNamesake(d, sorted)));

  async function refresh() {
    try {
      const [list, current] = await Promise.all([listDevices(), getStatus()]);
      devices = list;
      status = current;
      now = Math.floor(Date.now() / 1000);
      error = "";
    } catch (e) {
      error = errorMessage(e);
    }
  }

  $effect(() => {
    if (!wanted) return;
    untrack(() => {
      pairing = true;
      run += 1;
      wanted = false;
    });
  });

  $effect(() => {
    if (devices?.length === 0) pairing = true;
  });

  async function close() {
    pairing = false;
    await tick();
    addButton?.focus();
  }

  function announceRemoved(name: string) {
    removed = t("devices.removed", { name });
    void tick().then(() => heading?.focus());
  }

  onMount(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), 2000);
    return () => clearInterval(timer);
  });
</script>

<div class="devices">
  {#if error}<p class="error" role="alert">{t("error.generic", { message: error })}</p>{/if}
  <Alerts {alerts} {onconnection} onchanged={() => void refresh()} />
  <p class="sr-only" role="status">{removed}</p>

  {#if devices === null}
    {#if !error}<p class="muted">{t("editor.loading")}</p>{/if}
  {:else if pairing}
    {#key run}
      <PairingView
        {devices}
        lan={status?.lan ?? null}
        onclose={() => void close()}
        {onconnection}
      />
    {/key}
  {:else}
    <div class="head">
      <h2 bind:this={heading} tabindex="-1">{t("devices.title")}</h2>
      <button bind:this={addButton} type="button" class="add" onclick={() => (pairing = true)}>
        + {t("devices.add")}
      </button>
    </div>
    {#if twins}<p class="muted twins">{t("devices.twins")}</p>{/if}
    <ul>
      {#each sorted as device (device.id)}
        <DeviceCard
          {device}
          {now}
          twin={hasNamesake(device, sorted)}
          stale={unused(device, sorted, now)}
          onchanged={refresh}
          onremoved={announceRemoved}
        />
      {/each}
    </ul>
  {/if}

  {#if status}<TechnicalDetails {status} />{/if}
</div>

<style>
  .devices {
    max-width: 54rem;
    margin: 0 auto;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    margin-bottom: 0.7rem;
  }
  h2 {
    margin: 0;
    font-size: 1.2rem;
  }
  h2:focus:not(:focus-visible) {
    outline: none;
  }
  .add {
    background: var(--color-accent);
    border-color: var(--color-accent);
    color: var(--color-bg);
    font-weight: bold;
  }
  .twins {
    margin: 0 0 0.7rem;
    font-size: 0.9rem;
  }
  ul {
    display: grid;
    gap: 0.7rem;
    list-style: none;
    margin: 0;
    padding: 0;
  }
</style>
