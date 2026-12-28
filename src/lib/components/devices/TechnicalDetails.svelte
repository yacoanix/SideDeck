<script lang="ts">
  import type { Status } from "#lib/api/status.ts";
  import { t } from "#lib/i18n/index.ts";
  import { experimentalCpu } from "#lib/sensorSetup.ts";

  let { status }: { status: Status } = $props();

  const available = (ok: boolean) => (ok ? t("status.available") : t("status.unavailable"));
</script>

<details>
  <summary>{t("settings.details")}</summary>
  <dl>
    <dt>{t("status.server")}</dt>
    <dd>
      {status.serverRunning ? t("status.running", { port: status.port }) : t("status.stopped")}
    </dd>
    <dt>{t("status.adb")}</dt>
    <dd>
      {status.adbAvailable ? t("status.adbReady") : t("status.adbMissing")}
      {#each status.adbDevices as device (device.serial)}
        <br />{t("status.adbDevice", {
          serial: device.serial,
          state: device.state,
          reversed: device.reversed ? t("status.reversed") : "",
        })}
      {:else}
        {#if status.adbAvailable}<br />{t("status.noDevices")}{/if}
      {/each}
    </dd>
    <dt>{t("status.sources")}</dt>
    <dd>
      {t("status.native")}: {available(status.sources.native)}<br />
      {t("status.lhm")}: {available(status.sources.lhm)}<br />
      {t("status.afterburner")}: {available(status.sources.afterburner)}
      {#if status.sources.gpuExperimental}<br />{t("status.gpuExperimental")}{/if}
    </dd>
    <dt>{t("status.cpuService")}</dt>
    <dd>
      {t(`status.cpuService.${status.sources.cpuService}`)}
      {#if experimentalCpu(status.sources, status.intelCpu)}({t("status.cpuExperimental")}){/if}
    </dd>
    <dt>{t("status.fpsService")}</dt>
    <dd>{t(`status.fpsService.${status.sources.fpsService}`)}</dd>
  </dl>
</details>

<style>
  details {
    margin-top: 1.5rem;
    border-top: 1px solid var(--color-border);
    color: var(--color-muted);
    font-size: 0.9rem;
  }
  summary {
    cursor: pointer;
    padding: 0.7rem 0;
  }
  dl {
    display: grid;
    grid-template-columns: minmax(8rem, max-content) minmax(0, 1fr);
    gap: 0.5rem 1.5rem;
    margin: 0;
  }
  dt {
    color: var(--color-text);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  @media (max-width: 800px) {
    dl {
      grid-template-columns: minmax(0, 1fr);
      gap: 0.1rem;
    }
    dd {
      margin-bottom: 0.6rem;
    }
  }
</style>
