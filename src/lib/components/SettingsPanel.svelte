<script lang="ts">
  import { onMount } from "svelte";
  import {
    type Config,
    getAutostart,
    onAutostartChanged,
    setAutostart,
    setLan,
    THEMES,
  } from "#lib/api/config.ts";
  import BackupSettings from "#lib/components/BackupSettings.svelte";
  import PagePreview from "#lib/components/PagePreview.svelte";
  import UpdateSettings from "#lib/components/UpdateSettings.svelte";
  import { errorMessage, getStatus, type LanStatus } from "#lib/api/status.ts";
  import { validPort } from "#lib/editor/model.ts";
  import { t } from "#lib/i18n/index.ts";

  let {
    config = $bindable(),
    dirty,
    onreplaced,
  }: { config: Config; dirty: boolean; onreplaced: () => Promise<void> } = $props();

  const MIN_BRIGHTNESS = 10;
  const DEFAULT_BRIGHTNESS = 60;

  // The page the theme pictures draw: the first one with gauges.
  const sample = $derived(config.pages.find((p) => p.indicators.length > 0) ?? config.pages[0]);

  let autostart = $state(false);
  let error = $state("");
  let lan = $state<LanStatus | null>(null);
  let lanPort = $state(0);

  async function refreshLan() {
    try {
      const status = await getStatus();
      lan = status.lan;
      lanPort = status.lanPort;
    } catch {
      // The overview panel reports connection problems; this section just keeps its last state.
    }
  }

  /** The Wi-Fi switches act at once on the PC (they are not part of the saved config form). */
  async function applyLan(enabled: boolean, discovery: boolean) {
    try {
      const stored = await setLan(enabled, discovery);
      config.lanEnabled = stored.lanEnabled;
      config.discovery = stored.discovery;
      error = "";
    } catch (e) {
      error = errorMessage(e);
    }
    await refreshLan();
  }

  async function toggleAutostart(enabled: boolean) {
    try {
      autostart = await setAutostart(enabled);
      error = "";
    } catch (e) {
      error = errorMessage(e);
      autostart = await getAutostart().catch(() => false);
    }
  }

  onMount(() => {
    void refreshLan();
    const timer = setInterval(() => void refreshLan(), 3000);
    void getAutostart()
      .then((on) => (autostart = on))
      .catch(() => undefined);
    let off: (() => void) | undefined;
    void onAutostartChanged((on) => (autostart = on)).then((fn) => (off = fn));
    return () => {
      clearInterval(timer);
      off?.();
    };
  });
</script>

<section>
  <h2>{t("settings.title")}</h2>
  {#if error}<p class="error">{t("error.generic", { message: error })}</p>{/if}

  <fieldset>
    <legend>{t("settings.theme")}</legend>
    <div class="themes">
      {#each THEMES as theme (theme)}
        <label class="theme">
          {#if sample}
            <span class="thumb">
              <span class="screen"><PagePreview page={sample} {theme} /></span>
            </span>
          {/if}
          <span>
            <input type="radio" name="theme" value={theme} bind:group={config.theme} />
            {t(`settings.theme.${theme}`)}
          </span>
          {#if theme === "classicDay" || theme === "hifi"}
            <small class="muted">{t("settings.theme.oled")}</small>
          {/if}
        </label>
      {/each}
    </div>
    <p class="muted">{t("settings.theme.hint")}</p>
  </fieldset>

  <fieldset>
    <legend>{t("settings.animation")}</legend>
    {#each ["continuous", "smooth", "off"] as const as mode (mode)}
      <label class="inline">
        <input type="radio" name="animation" value={mode} bind:group={config.animation} />
        {t(`settings.animation.${mode}`)}
      </label>
    {/each}
    <p class="muted">{t("settings.animation.hint")}</p>
  </fieldset>

  <fieldset>
    <legend>{t("settings.brightness")}</legend>
    <label class="inline">
      <input
        type="radio"
        name="brightness"
        checked={config.panelBrightness == null}
        onchange={() => (config.panelBrightness = undefined)}
      />
      {t("settings.brightness.own")}
    </label>
    <label class="inline">
      <input
        type="radio"
        name="brightness"
        checked={config.panelBrightness != null}
        onchange={() => (config.panelBrightness = DEFAULT_BRIGHTNESS)}
      />
      {t("settings.brightness.fixed")}
    </label>
    {#if config.panelBrightness != null}
      <label class="inline">
        <input
          type="range"
          min={MIN_BRIGHTNESS}
          max="100"
          step="5"
          aria-label={t("settings.brightness.level")}
          bind:value={config.panelBrightness}
        />
        <output>{config.panelBrightness} %</output>
      </label>
    {/if}
    <p class="muted">{t("settings.brightness.hint")}</p>
  </fieldset>

  <fieldset>
    <legend>{t("settings.autoPages")}</legend>
    <label class="inline">
      <input type="checkbox" bind:checked={config.autoPages} />
      {t("settings.autoPages.enable")}
    </label>
    <p class="muted">{t("settings.autoPages.hint")}</p>
  </fieldset>

  <fieldset>
    <legend>{t("settings.connection")}</legend>
    <p>{t("settings.port", { port: config.port })}</p>
    <label class="inline">
      <input type="checkbox" bind:checked={config.adbAutoReverse} />
      {t("settings.adbAutoReverse")}
    </label>
    <label class="inline">
      <input type="checkbox" bind:checked={config.adbAutoOpen} disabled={!config.adbAutoReverse} />
      {t("settings.adbAutoOpen")}
    </label>
    <p class="muted">{t("settings.adbAutoOpen.hint")}</p>
  </fieldset>

  <fieldset>
    <legend>{t("settings.wifi")}</legend>
    <label class="inline">
      <input
        type="checkbox"
        checked={config.lanEnabled}
        onchange={(e) => applyLan(e.currentTarget.checked, config.discovery)}
      />
      {t("settings.wifi.enable")}
    </label>
    <p class="muted">{t("settings.wifi.hint")}</p>
    <label class="inline">
      <input
        type="checkbox"
        checked={config.discovery}
        disabled={!config.lanEnabled}
        onchange={(e) => applyLan(config.lanEnabled, e.currentTarget.checked)}
      />
      {t("settings.wifi.discovery")}
    </label>
    {#if config.lanEnabled}
      <p class="muted">{t("settings.wifi.port", { port: lanPort || config.lanPort })}</p>
      {#if lan?.listening.length}
        <p>{t("settings.wifi.listening", { addresses: lan.listening.join(", ") })}</p>
      {:else if lan?.noPrivateNetwork}
        <p class="warn">{t("settings.wifi.noPrivate")}</p>
      {/if}
      {#if lan?.error}<p class="error">{lan.error}</p>{/if}
      {#if lan?.fingerprint}
        <p class="muted">{t("settings.wifi.fingerprint")}</p>
        <p><code class="fp">{lan.fingerprint}</code></p>
      {/if}
      <p class="muted">{t("settings.wifi.firewall")}</p>
    {/if}
  </fieldset>

  <fieldset>
    <legend>{t("settings.sensors")}</legend>
    <p class="muted">{t("settings.sensors.native")}</p>
    <label class="inline">
      <input type="checkbox" bind:checked={config.sensors.lhmEnabled} />
      {t("settings.sensors.lhm")}
    </label>
    <label class="inline port">
      {t("settings.sensors.lhmPort")}
      <input
        type="number"
        min="1"
        max="65535"
        bind:value={config.sensors.lhmPort}
        disabled={!config.sensors.lhmEnabled}
        aria-invalid={!validPort(config.sensors.lhmPort)}
      />
    </label>
    {#if config.sensors.lhmEnabled && !validPort(config.sensors.lhmPort)}
      <p class="error">{t("error.port.invalid")}</p>
    {/if}
    <label class="inline">
      <input type="checkbox" bind:checked={config.sensors.afterburnerEnabled} />
      {t("settings.sensors.afterburner")}
    </label>
    <p class="muted">{t("settings.sensors.hint")}</p>
  </fieldset>

  <fieldset>
    <legend>{t("settings.system")}</legend>
    <label class="inline">
      <input
        type="checkbox"
        checked={autostart}
        onchange={(e) => toggleAutostart(e.currentTarget.checked)}
      />
      {t("settings.autostart")}
    </label>
    <p class="muted">{t("settings.autostart.hint")}</p>
  </fieldset>

  <BackupSettings {dirty} {onreplaced} />

  <UpdateSettings bind:checkUpdates={config.checkUpdates} />
</section>

<style>
  .themes {
    display: grid;
    grid-template-columns: repeat(auto-fill, 201px);
    gap: 0.75rem;
  }
  .theme {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }
  /* The reference tablet screen (1340x800) at 15 %. */
  .thumb {
    display: block;
    position: relative;
    width: 201px;
    height: 120px;
    overflow: hidden;
    pointer-events: none;
  }
  .screen {
    display: block;
    position: relative;
    width: 1340px;
    height: 800px;
    transform: scale(0.15);
    transform-origin: 0 0;
  }
  fieldset {
    border: 1px solid var(--color-border);
    border-radius: 8px;
    margin: 0 0 1rem;
  }
  legend {
    color: var(--color-accent);
    padding: 0 0.4rem;
  }
  .port input {
    width: 6rem;
  }
  .fp {
    font-family: ui-monospace, Consolas, monospace;
    word-spacing: 0.4em;
    overflow-wrap: anywhere;
  }
  .warn {
    color: var(--color-warn);
  }
  .inline {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    padding: 0.2rem 0;
  }
</style>
