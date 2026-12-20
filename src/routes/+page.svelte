<script lang="ts">
  import { onMount } from "svelte";
  import { errorMessage, getStatus, newPairingCode, type Status } from "$lib/api/status";
  import { t } from "$lib/i18n";

  let status = $state<Status | null>(null);
  let error = $state<string | null>(null);
  let code = $state<string | null>(null);
  let secondsLeft = $state(0);

  async function refresh() {
    try {
      status = await getStatus();
      error = null;
    } catch (e) {
      error = errorMessage(e);
    }
  }

  async function generate() {
    try {
      const issued = await newPairingCode();
      code = issued.code;
      secondsLeft = issued.expiresInSecs;
    } catch (e) {
      error = errorMessage(e);
    }
  }

  onMount(() => {
    void refresh();
    const timer = setInterval(() => {
      void refresh();
      if (secondsLeft > 0) secondsLeft -= 1;
    }, 1000);
    return () => clearInterval(timer);
  });

  const available = (ok: boolean) => (ok ? t("status.available") : t("status.unavailable"));
</script>

<main>
  <h1>{t("app.title")}</h1>

  {#if error}
    <p class="error">{t("error.generic", { message: error })}</p>
  {/if}

  {#if status}
    <section>
      <h2>{t("status.title")}</h2>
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
          {t("status.sources")}: {t("status.afterburner")}
          {available(status.sources.afterburner)},
          {t("status.rtss")}
          {available(status.sources.rtss)}
        </li>
        <li>{t("pairing.title")}: {t("status.paired", { count: status.pairedDevices })}</li>
      </ul>
    </section>
  {/if}

  <section>
    <h2>{t("pairing.title")}</h2>
    <p class="muted">{t("pairing.hint")}</p>
    <button onclick={generate}>{t("pairing.generate")}</button>
    {#if code}
      <p class="code">{secondsLeft > 0 ? code : "------"}</p>
      <p class="muted">
        {secondsLeft > 0 ? t("pairing.expires", { seconds: secondsLeft }) : t("pairing.expired")}
      </p>
    {/if}
  </section>
</main>

<style>
  :global(body) {
    margin: 0;
    background: var(--color-bg);
    color: var(--color-text);
    font-family: var(--font-sans);
  }
  main {
    padding: 2rem;
    max-width: 48rem;
  }
  h1,
  h2 {
    color: var(--color-accent);
  }
  section {
    margin-bottom: 2rem;
  }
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
  .muted {
    color: var(--color-muted);
  }
  .error {
    color: var(--color-danger);
  }
  button {
    background: var(--color-surface);
    color: var(--color-accent);
    border: 1px solid var(--color-accent);
    border-radius: 6px;
    padding: 0.5rem 1rem;
    cursor: pointer;
  }
  .code {
    font-family: var(--font-mono);
    font-size: 2.5rem;
    letter-spacing: 0.3em;
    color: var(--color-accent);
  }
</style>
