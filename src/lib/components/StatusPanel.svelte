<script lang="ts">
  import { onMount } from "svelte";
  import {
    errorMessage,
    getStatus,
    installPawnIo,
    openReleasesPage,
    type PawnIoOutcome,
    type Status,
  } from "#lib/api/status.ts";
  import { t } from "#lib/i18n/index.ts";
  import { experimentalCpu, sensorProblems } from "#lib/sensorSetup.ts";

  let status = $state<Status | null>(null);
  let error = $state("");
  let installing = $state(false);
  let outcome = $state<PawnIoOutcome | null>(null);
  let actionError = $state("");
  const problems = $derived(status ? sensorProblems(status.sources, status.pawnIo) : []);

  async function installDriver() {
    installing = true;
    outcome = null;
    actionError = "";
    try {
      outcome = await installPawnIo();
      await refresh();
    } catch (e) {
      actionError = errorMessage(e);
    } finally {
      installing = false;
    }
  }

  async function download() {
    actionError = "";
    try {
      await openReleasesPage();
    } catch (e) {
      actionError = errorMessage(e);
    }
  }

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
        {available(status.sources.afterburner)}
      </li>
      {#if status.sources.gpuExperimental}
        <li class="muted">{t("status.gpuExperimental")}</li>
      {/if}
      <li>
        {t("status.cpuService")}: {t(`status.cpuService.${status.sources.cpuService}`)}
        {#if experimentalCpu(status.sources, status.intelCpu)}
          <span class="muted">({t("status.cpuExperimental")})</span>
        {/if}
      </li>
      <li>
        {t("status.fpsService")}: {t(`status.fpsService.${status.sources.fpsService}`)}
      </li>
      {#each problems as problem (problem)}
        <li class="problem">
          <span>{t(`setup.${problem}`)}</span>
          {#if problem === "serviceMissing" || problem === "serviceOutdated"}
            <button type="button" onclick={() => void download()}>{t("setup.download")}</button>
          {:else}
            <button type="button" disabled={installing} onclick={() => void installDriver()}>
              {installing ? t("setup.installing") : t("setup.installPawnIo")}
            </button>
          {/if}
        </li>
      {/each}
      {#if outcome}<li class="muted">{t(`setup.outcome.${outcome}`)}</li>{/if}
      {#if actionError}
        <li class="error">{t("error.generic", { message: actionError })}</li>
      {/if}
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
  .problem {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.75rem;
  }
  .indent {
    padding-left: 1.5rem;
  }
</style>
