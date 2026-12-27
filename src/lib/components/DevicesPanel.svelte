<script lang="ts">
  import { onMount } from "svelte";
  import { type DeviceInfo, listDevices, revokeDevice } from "#lib/api/config.ts";
  import { errorMessage } from "#lib/api/status.ts";
  import { formatTimestamp } from "#lib/editor/format.ts";
  import { t } from "#lib/i18n/index.ts";

  let devices = $state<DeviceInfo[]>([]);
  let error = $state("");
  let confirming = $state<string | null>(null);

  async function refresh() {
    try {
      devices = await listDevices();
    } catch (e) {
      error = errorMessage(e);
    }
  }

  async function revoke(id: string) {
    if (confirming !== id) {
      confirming = id;
      return;
    }
    confirming = null;
    try {
      await revokeDevice(id);
      error = "";
    } catch (e) {
      error = errorMessage(e);
    }
    await refresh();
  }

  onMount(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), 5000);
    return () => clearInterval(timer);
  });
</script>

<section>
  <h2>{t("devices.title")}</h2>
  {#if error}<p class="error">{t("error.generic", { message: error })}</p>{/if}
  {#if devices.length === 0}
    <p class="muted">{t("devices.none")}</p>
  {:else}
    <table>
      <thead>
        <tr>
          <th>{t("devices.name")}</th>
          <th>{t("devices.created")}</th>
          <th>{t("devices.lastSeen")}</th>
          <th></th>
        </tr>
      </thead>
      <tbody>
        {#each devices as device (device.id)}
          <tr>
            <td>{device.name}</td>
            <td>{formatTimestamp(device.createdAt)}</td>
            <td>{formatTimestamp(device.lastSeen)}</td>
            <td>
              <button type="button" class="danger" onclick={() => revoke(device.id)}>
                {confirming === device.id ? t("devices.confirm") : t("devices.revoke")}
              </button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    <p class="muted">{t("devices.revokeHint")}</p>
  {/if}
</section>

<style>
  table {
    border-collapse: collapse;
    width: 100%;
  }
  th,
  td {
    text-align: left;
    padding: 0.4rem 0.6rem;
    border-bottom: 1px solid var(--color-border);
  }
  th {
    color: var(--color-muted);
    font-weight: normal;
  }
</style>
