<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import type { DeviceInfo } from "#lib/api/config.ts";
  import { errorMessage, type LanStatus, newPairingCode } from "#lib/api/status.ts";
  import { countdown, newDevice } from "#lib/devices.ts";
  import { qrShape } from "#lib/editor/qr.ts";
  import { t } from "#lib/i18n/index.ts";

  /** A pairing code on screen. Leaving unmounts it, and the code with it. */
  let {
    devices,
    lan,
    onclose,
    onconnection,
  }: {
    devices: DeviceInfo[];
    lan: LanStatus | null;
    onclose: () => void;
    onconnection: () => void;
  } = $props();

  /** How long the success stays before going back to the list. */
  const DONE_MS = 4000;

  // The devices there were on arrival: any other one is the one just paired.
  const known = untrack(() => new Set(devices.map((d) => d.id)));
  /** Nothing to go back to: this is the whole tab. */
  const first = known.size === 0;

  let code = $state("");
  let qr = $state<{ size: number; path: string } | null>(null);
  let expiresAt = $state(0);
  let now = $state(Date.now());
  let error = $state("");
  let asking = $state(false);
  let paired = $state<string | null>(null);
  let heading = $state<HTMLHeadingElement>();
  /** The typed code is folded away, unless there is no QR to scan. */
  let typing = $state(false);
  let done: ReturnType<typeof setTimeout> | undefined;

  const secondsLeft = $derived(Math.max(0, Math.ceil((expiresAt - now) / 1000)));
  const expired = $derived(expiresAt > 0 && secondsLeft === 0);
  const usbOnly = $derived(lan !== null && lan.listening.length === 0);

  async function generate() {
    asking = true;
    try {
      const issued = await newPairingCode();
      code = `${issued.code}-${issued.tag}`;
      qr = issued.qr ? qrShape(issued.qr.rows) : null;
      if (!qr) typing = true;
      now = Date.now();
      expiresAt = now + issued.expiresInSecs * 1000;
      error = "";
    } catch (e) {
      error = errorMessage(e);
    } finally {
      asking = false;
    }
  }

  async function regenerate() {
    await generate();
    await tick();
    heading?.focus();
  }

  $effect(() => {
    const device = newDevice(known, devices);
    if (!device || paired !== null) return;
    paired = device.name;
    code = "";
    qr = null;
    done = setTimeout(onclose, DONE_MS);
  });

  onMount(() => {
    void generate();
    if (!first) heading?.focus();
    const timer = setInterval(() => (now = Date.now()), 500);
    return () => {
      clearInterval(timer);
      clearTimeout(done);
    };
  });
</script>

<div class="head">
  <h2 bind:this={heading} tabindex="-1">
    {first ? t("devices.emptyTitle") : t("devices.add")}
  </h2>
  {#if !first && paired === null}
    <button type="button" onclick={onclose}>← {t("pairing.back")}</button>
  {/if}
</div>
{#if first && paired === null}<p class="lead">{t("devices.emptyText")}</p>{/if}

<div role="status">
  {#if paired !== null}
    <div class="card success">
      <span class="tick" aria-hidden="true">✓</span>
      <p>{t("pairing.done", { name: paired })}</p>
      <button type="button" class="primary" onclick={onclose}>{t("button.apply")}</button>
    </div>
  {:else if expired}
    <span class="sr-only">{t("pairing.expired")}</span>
  {/if}
</div>

{#if paired === null}
  {#if usbOnly}
    <div class="card note">
      <p>{t(lan?.enabled ? "pairing.usbOnly.on" : "pairing.usbOnly.off")}</p>
      <button type="button" onclick={onconnection}>{t("alert.openConnection")}</button>
    </div>
  {/if}
  {#if error}<p class="error" role="alert">{t("error.generic", { message: error })}</p>{/if}

  <div class="card pair">
    <div class="code-side">
      {#if expired || (!code && error)}
        <div class="placeholder">
          <p>{expired ? t("pairing.expired") : t("pairing.failed")}</p>
          <button type="button" class="primary" disabled={asking} onclick={() => void regenerate()}>
            {t("pairing.again")}
          </button>
        </div>
      {:else if qr}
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
      {:else}
        <div class="placeholder">
          <p>{code ? t("pairing.qr.none") : t("editor.loading")}</p>
        </div>
      {/if}
    </div>

    <div class="guide">
      <ol>
        <li>{t("pairing.step1")}</li>
        <li>{t("pairing.step2")}</li>
        <li>{t("pairing.step3")}</li>
      </ol>
      {#if code && !expired}
        <p class="timer">{t("pairing.expires", { time: countdown(secondsLeft) })}</p>
        <p class="muted small">{t("pairing.secret")}</p>
        <details bind:open={typing}>
          <summary>{t("pairing.cantScan")}</summary>
          <p class="small">{t("pairing.type")}</p>
          <p class="code">{code}</p>
          <p class="muted small">{t("pairing.typeSafety")}</p>
        </details>
      {/if}
      {#if lan?.fingerprint}
        <details>
          <summary>{t("pairing.verify")}</summary>
          <p class="small">{t("pairing.fingerprint")}</p>
          <p><code class="fp">{lan.fingerprint}</code></p>
        </details>
      {/if}
    </div>
  </div>
{/if}

<style>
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
  .lead {
    margin: 0 0 0.9rem;
  }
  .card {
    background: var(--color-surface);
    border: 1px solid var(--color-border);
    border-radius: 10px;
    padding: 1rem;
    margin-bottom: 0.9rem;
  }
  .note,
  .success {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.6rem 1rem;
  }
  .note {
    border-color: var(--color-warn);
    padding-block: 0.6rem;
  }
  .note p,
  .success p {
    flex: 1 1 16rem;
    margin: 0;
    overflow-wrap: anywhere;
  }
  .success {
    border-color: var(--color-accent);
    font-size: 1.15rem;
  }
  .tick {
    color: var(--color-accent);
    font-size: 1.8rem;
  }
  .success button {
    font-size: 1rem;
  }
  .pair {
    display: grid;
    grid-template-columns: minmax(0, 20rem) minmax(0, 1fr);
    gap: 1.5rem;
    align-items: start;
  }
  .qr,
  .placeholder {
    display: block;
    box-sizing: border-box;
    width: 100%;
    aspect-ratio: 1;
    border-radius: 8px;
  }
  .qr rect {
    fill: var(--color-qr-light);
  }
  .qr path {
    fill: var(--color-qr-dark);
  }
  .placeholder {
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 0.8rem;
    padding: 1rem;
    text-align: center;
    border: 2px dashed var(--color-border);
    color: var(--color-muted);
  }
  .placeholder p {
    margin: 0;
  }
  .guide {
    min-width: 0;
  }
  ol {
    list-style: none;
    counter-reset: step;
    margin: 0 0 1rem;
    padding: 0;
  }
  li {
    counter-increment: step;
    display: grid;
    grid-template-columns: 1.8rem minmax(0, 1fr);
    gap: 0.7rem;
    margin-bottom: 0.7rem;
    line-height: 1.6rem;
  }
  li::before {
    content: counter(step);
    display: grid;
    place-items: center;
    width: 1.7rem;
    height: 1.7rem;
    border: 1px solid var(--color-accent);
    border-radius: 50%;
    color: var(--color-accent);
  }
  .timer {
    margin: 0 0 0.3rem;
    font-variant-numeric: tabular-nums;
  }
  .small {
    font-size: 0.9rem;
  }
  details {
    border-top: 1px solid var(--color-border);
  }
  summary {
    cursor: pointer;
    padding: 0.6rem 0;
  }
  details p {
    margin: 0 0 0.6rem;
  }
  .code {
    font-family: var(--font-mono);
    font-size: 1.9rem;
    letter-spacing: 0.12em;
    color: var(--color-accent);
    user-select: all;
  }
  .fp {
    font-family: var(--font-mono);
    word-spacing: 0.4em;
    overflow-wrap: anywhere;
  }
  @media (max-width: 800px) {
    .pair {
      grid-template-columns: minmax(0, 1fr);
    }
    .code-side {
      width: min(20rem, 100%);
      justify-self: center;
    }
  }
</style>
