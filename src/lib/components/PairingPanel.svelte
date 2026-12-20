<script lang="ts">
  import { onMount } from "svelte";
  import { errorMessage, getStatus, newPairingCode } from "$lib/api/status";
  import { t } from "$lib/i18n";

  /** Increment to request a new code (the tray's "New pairing code"). */
  let { request = 0 }: { request?: number } = $props();

  let code = $state<string | null>(null);
  let tag = $state("");
  let secondsLeft = $state(0);
  let error = $state("");
  /** Fingerprint of this PC's certificate: the tablet shows it too, and the user compares both. */
  let fingerprint = $state("");

  async function loadFingerprint() {
    try {
      fingerprint = (await getStatus()).lan.fingerprint;
    } catch {
      // The status panel reports problems; the code works without it.
    }
  }

  async function generate() {
    try {
      const issued = await newPairingCode();
      code = issued.code;
      tag = issued.tag;
      secondsLeft = issued.expiresInSecs;
      error = "";
      void loadFingerprint();
    } catch (e) {
      error = errorMessage(e);
    }
  }

  let lastRequest = 0;
  $effect(() => {
    if (request !== lastRequest) {
      lastRequest = request;
      void generate();
    }
  });

  onMount(() => {
    void loadFingerprint();
    const timer = setInterval(() => {
      if (secondsLeft > 0) secondsLeft -= 1;
    }, 1000);
    return () => clearInterval(timer);
  });
</script>

<section>
  <h2>{t("pairing.title")}</h2>
  <p class="muted">{t("pairing.hint")}</p>
  {#if error}<p class="error">{t("error.generic", { message: error })}</p>{/if}
  <button type="button" onclick={generate}>{t("pairing.generate")}</button>
  {#if fingerprint}
    <p class="muted">{t("pairing.fingerprint")}</p>
    <p><code class="fp">{fingerprint}</code></p>
  {/if}
  {#if code}
    <p class="code">{secondsLeft > 0 ? `${code}-${tag}` : "------"}</p>
    <p class="muted">
      {secondsLeft > 0 ? t("pairing.expires", { seconds: secondsLeft }) : t("pairing.expired")}
    </p>
  {/if}
</section>

<style>
  .fp {
    font-family: ui-monospace, Consolas, monospace;
    word-spacing: 0.4em;
    overflow-wrap: anywhere;
  }
  .code {
    font-family: var(--font-mono);
    font-size: 2rem;
    letter-spacing: 0.2em;
    color: var(--color-accent);
    margin: 0.5rem 0;
  }
</style>
