<script lang="ts">
  import { onMount } from "svelte";
  import { errorMessage, getStatus, newPairingCode } from "#lib/api/status.ts";
  import { qrShape } from "#lib/editor/qr.ts";
  import { t } from "#lib/i18n/index.ts";

  /** Increment to request a new code (the tray's "New pairing code"). */
  let { request = 0 }: { request?: number } = $props();

  let code = $state<string | null>(null);
  let tag = $state("");
  let secondsLeft = $state(0);
  let qr = $state<{ size: number; path: string } | null>(null);
  let error = $state("");
  /** Fingerprint of this PC's certificate: the tablet shows it too, and the user compares both. */
  let fingerprint = $state("");
  /** Wi-Fi mode serves nothing, so the QR can only pair over USB. */
  let usbOnly = $state(false);

  async function loadLan() {
    try {
      const { lan } = await getStatus();
      fingerprint = lan.fingerprint;
      usbOnly = lan.listening.length === 0;
    } catch {
      // The status panel reports problems; the code works without it.
    }
  }

  async function generate() {
    try {
      const issued = await newPairingCode();
      code = issued.code;
      tag = issued.tag;
      qr = issued.qr ? qrShape(issued.qr.rows) : null;
      secondsLeft = issued.expiresInSecs;
      error = "";
      void loadLan();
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
    void loadLan();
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
    {#if qr && secondsLeft > 0}
      <p class="muted">{t("pairing.qr.hint")}</p>
      {#if usbOnly}<p class="muted">{t("pairing.qr.usbOnly")}</p>{/if}
      <svg
        class="qr"
        viewBox="0 0 {qr.size} {qr.size}"
        shape-rendering="crispEdges"
        role="img"
        aria-label={t("pairing.qr.label")}
      >
        <rect width={qr.size} height={qr.size} />
        <path d={qr.path} />
      </svg>
    {:else if qr}
      <p class="qr expired">{t("pairing.qr.expired")}</p>
    {/if}
  {/if}
</section>

<style>
  .fp {
    font-family: ui-monospace, Consolas, monospace;
    word-spacing: 0.4em;
    overflow-wrap: anywhere;
  }
  .qr {
    display: block;
    width: min(20rem, 100%);
    aspect-ratio: 1;
  }
  .qr rect {
    fill: var(--color-qr-light);
  }
  .qr path {
    fill: var(--color-qr-dark);
  }
  .expired {
    display: grid;
    place-items: center;
    box-sizing: border-box;
    padding: 1rem;
    text-align: center;
    border: 2px dashed var(--color-border);
    color: var(--color-muted);
  }
  .code {
    font-family: var(--font-mono);
    font-size: 2rem;
    letter-spacing: 0.2em;
    color: var(--color-accent);
    margin: 0.5rem 0;
  }
</style>
