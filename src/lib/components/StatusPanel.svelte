<script lang="ts">
  import { onMount } from "svelte";
  import { errorMessage, getStatus, type Status } from "$lib/api/status";
  import { t } from "$lib/i18n";

  let status = $state<Status | null>(null);
  let error = $state("");

  async function refresh() {
    try {
      status = await getStatus();
      error = "";
    } catch (e) {
      error = errorMessage(e);
    }
  }

  onMount(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), 2000);
    return () => clearInterval(timer);
  });

  const available = (ok: boolean) => (ok ? t("status.available") : t("status.unavailable"));
</script>

<section>
  <h2>{t("status.title")}</h2>
  {#if error}<p class="error">{t("error.generic", { message: error })}</p>{/if}
  {#if status}
    <ul>
      <li>
        {t("status.server")}:
        {status.serverRunning ? t("status.running", { port: status.port }) : t("status.stopped")}
        {#if status.serverError}<span class="error">({status.serverError})</span>{/if}
      </li>
      <li>
        {t("status.adb")}: {status.adbAvailable ? t("status.adbReady") : t("status.adbMissing")}
      </li>
      {#each status.adbDevices as device (device.serial)}
        <li class="indent">
          {t("status.adbDevice", {
            serial: device.serial,
            state: device.state,
            reversed: device.reversed ? t("status.reversed") : "",
          })}
        </li>
      {:else}
        {#if status.adbAvailable}<li class="indent muted">{t("status.noDevices")}</li>{/if}
      {/each}
      <li>
        {t("status.sources")}: {t("status.native")}
        {available(status.sources.native)}, {t("status.lhm")}
        {available(status.sources.lhm)}, {t("status.afterburner")}
        {available(status.sources.afterburner)}, {t("status.rtss")}
        {available(status.sources.rtss)}
      </li>
      <li>
        {t("status.cpuService")}: {t(`status.cpuService.${status.sources.cpuService}`)}
      </li>
      <li>
        {t("status.fpsService")}: {t(`status.fpsService.${status.sources.fpsService}`)}
      </li>
      <li>{t("pairing.title")}: {t("status.paired", { count: status.pairedDevices })}</li>
    </ul>
  {/if}
</section>

<style>
  ul {
    list-style: none;
    padding: 0;
  }
  li {
    padding: 0.2rem 0;
  }
  .indent {
    padding-left: 1.5rem;
  }
</style>
