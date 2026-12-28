<script lang="ts">
  import {
    errorMessage,
    installPawnIo,
    openReleasesPage,
    type PawnIoOutcome,
  } from "#lib/api/status.ts";
  import type { Alert } from "#lib/devices.ts";
  import { t } from "#lib/i18n/index.ts";

  /** The real problems, each with what fixes it. Nothing is drawn while all is well. */
  let {
    alerts,
    onconnection,
    onchanged,
  }: { alerts: Alert[]; onconnection: () => void; onchanged: () => void } = $props();

  let installing = $state(false);
  let outcome = $state<PawnIoOutcome | null>(null);
  let failure = $state("");

  async function installDriver() {
    installing = true;
    outcome = null;
    failure = "";
    try {
      outcome = await installPawnIo();
      onchanged();
    } catch (e) {
      failure = errorMessage(e);
    } finally {
      installing = false;
    }
  }

  async function download() {
    failure = "";
    try {
      await openReleasesPage();
    } catch (e) {
      failure = errorMessage(e);
    }
  }

  function text(alert: Alert): string {
    switch (alert.kind) {
      case "server":
        return t("alert.server", { message: alert.message });
      case "noAdb":
        return t("alert.noAdb");
      case "unauthorized":
        return t("settings.usb.unauthorized");
      case "wifiFailed":
        return t("settings.wifi.failed", { message: alert.message });
      case "noPrivate":
        return t("settings.wifi.noPrivate");
      case "sensors":
        return t(`setup.${alert.problem}`);
      case "cpuService":
        return `${t("status.cpuService")}: ${t(`status.cpuService.${alert.state}`)}`;
      case "fpsService":
        return `${t("status.fpsService")}: ${t(`status.fpsService.${alert.state}`)}`;
    }
  }

  function action(alert: Alert): "connection" | "download" | "pawnIo" | null {
    switch (alert.kind) {
      case "noAdb":
      case "wifiFailed":
      case "noPrivate":
        return "connection";
      case "sensors":
        return alert.problem.startsWith("service") ? "download" : "pawnIo";
      case "cpuService":
      case "fpsService":
        return alert.state === "appOutdated" ? "download" : null;
      default:
        return null;
    }
  }

  const items = $derived(alerts.map((alert) => ({ text: text(alert), fix: action(alert) })));
</script>

<div class="alerts" role="alert">
  {#each items as { text, fix } (text)}
    <div class="alert">
      <span class="mark" aria-hidden="true">!</span>
      <p>{text}</p>
      {#if fix === "connection"}
        <button type="button" onclick={onconnection}>{t("alert.openConnection")}</button>
      {:else if fix === "download"}
        <button type="button" onclick={() => void download()}>{t("setup.download")}</button>
      {:else if fix === "pawnIo"}
        <button type="button" disabled={installing} onclick={() => void installDriver()}>
          {installing ? t("setup.installing") : t("setup.installPawnIo")}
        </button>
      {/if}
    </div>
  {/each}
</div>
<div role="status">
  {#if outcome}<p class="muted">{t(`setup.outcome.${outcome}`)}</p>{/if}
  {#if failure}<p class="error">{t("error.generic", { message: failure })}</p>{/if}
</div>

<style>
  .alert {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 0.8rem;
    border: 1px solid var(--color-warn);
    border-radius: 10px;
    background: var(--color-surface);
    padding: 0.6rem 1rem;
    margin-bottom: 0.6rem;
  }
  .mark {
    flex: none;
    display: grid;
    place-items: center;
    width: 1.3rem;
    height: 1.3rem;
    border-radius: 50%;
    background: var(--color-warn);
    color: var(--color-bg);
    font-weight: bold;
  }
  p {
    flex: 1 1 16rem;
    min-width: 0;
    margin: 0;
    overflow-wrap: anywhere;
  }
</style>
