<script lang="ts">
  import { tick } from "svelte";
  import { type DeviceInfo, renameDevice, revokeDevice } from "#lib/api/config.ts";
  import { errorMessage } from "#lib/api/status.ts";
  import { NAME_LIMIT, nameProblem, timeAgo } from "#lib/devices.ts";
  import { formatDate, formatTimestamp } from "#lib/editor/format.ts";
  import { locale, t } from "#lib/i18n/index.ts";

  let {
    device,
    twin,
    stale,
    now,
    onchanged,
    onremoved,
  }: {
    device: DeviceInfo;
    /** Another device has the same name: show what tells them apart. */
    twin: boolean;
    stale: boolean;
    now: number;
    onchanged: () => Promise<void>;
    onremoved: (name: string) => void;
  } = $props();

  /** The name being typed, or null while not renaming. */
  let draft = $state<string | null>(null);
  let removing = $state(false);
  let busy = $state(false);
  let saved = $state(false);
  let error = $state("");

  let input = $state<HTMLInputElement>();
  let renameButton = $state<HTMLButtonElement>();
  let removeButton = $state<HTMLButtonElement>();
  let keepButton = $state<HTMLButtonElement>();

  const problem = $derived(draft === null ? null : nameProblem(draft));
  const activity = $derived(device.connection?.activity ?? "away");
  const transport = $derived(device.connection?.transport ?? device.lastTransport);
  const via = $derived(transport ? t(`devices.via.${transport}`) : "");

  async function startRename() {
    removing = false;
    saved = false;
    error = "";
    draft = device.name;
    await tick();
    input?.select();
  }

  async function stopRename(refocus: boolean) {
    draft = null;
    if (!refocus) return;
    await tick();
    renameButton?.focus();
  }

  async function commit(refocus: boolean) {
    if (draft === null || busy) return;
    const name = draft.trim();
    if (name === device.name || (!refocus && problem)) return stopRename(refocus);
    if (problem) return;
    busy = true;
    try {
      await renameDevice(device.id, name);
      await onchanged();
      saved = true;
      setTimeout(() => (saved = false), 3000);
      await stopRename(refocus);
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  async function askRemove() {
    draft = null;
    error = "";
    removing = true;
    await tick();
    // The safe choice gets the focus, so a second Enter removes nothing.
    keepButton?.focus();
  }

  async function keep() {
    removing = false;
    await tick();
    removeButton?.focus();
  }

  async function remove(event: MouseEvent) {
    // The second click of a double click never confirms.
    if (event.detail > 1 || busy) return;
    busy = true;
    try {
      await revokeDevice(device.id);
      onremoved(device.name);
      await onchanged();
    } catch (e) {
      error = errorMessage(e);
      busy = false;
    }
  }
</script>

<li class={["card", { stale }]}>
  <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
    <rect x="2" y="4.5" width="20" height="15" rx="2.5" />
    <path d="M19 10.5v3" />
  </svg>

  <div class="about">
    {#if draft === null}
      <div class="head">
        <h3>{device.name}</h3>
        {#if stale}
          <span class="badge">
            {t("devices.unusedSince", { date: formatDate(device.lastSeen) })}
          </span>
        {/if}
        <span class="saved" aria-live="polite">{saved ? `✓ ${t("editor.saved")}` : ""}</span>
      </div>
    {:else}
      <form
        onsubmit={(e) => {
          e.preventDefault();
          void commit(true);
        }}
        onfocusout={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget as Node | null)) void commit(false);
        }}
      >
        <input
          bind:this={input}
          bind:value={draft}
          maxlength={NAME_LIMIT}
          onkeydown={(e) => {
            if (e.key !== "Escape") return;
            e.preventDefault();
            void stopRename(true);
          }}
          aria-label={t("devices.newName", { name: device.name })}
          aria-invalid={problem !== null}
          aria-describedby={problem ? `problem-${device.id}` : undefined}
        />
        <button type="submit" class="primary" disabled={problem !== null}>
          {t("devices.save")}
        </button>
        <button type="button" onclick={() => void stopRename(true)}>{t("button.cancel")}</button>
        {#if problem}
          <span id="problem-{device.id}" class="error" role="alert">
            {t(`devices.name.${problem}`)}
          </span>
        {/if}
      </form>
    {/if}

    <p class="state {activity}">
      <span class="dot" aria-hidden="true"></span>
      {#if device.connection}
        <span>{t(`devices.${device.connection.activity}`)}</span>
      {:else}
        <span>{t("devices.seen", { when: timeAgo(device.lastSeen, now, locale) })}</span>
      {/if}
      {#if via}<span class="via">· {via}</span>{/if}
    </p>
    {#if twin}
      <p class="muted">{t("devices.pairedOn", { date: formatTimestamp(device.createdAt) })}</p>
    {/if}
    {#if error}<p class="error" role="alert">{t("error.generic", { message: error })}</p>{/if}
  </div>

  <div class="actions">
    <button
      bind:this={renameButton}
      type="button"
      disabled={draft !== null || removing}
      aria-label={t("devices.renameNamed", { name: device.name })}
      onclick={() => void startRename()}
    >
      {t("devices.rename")}
    </button>
    <button
      bind:this={removeButton}
      type="button"
      class="quit"
      disabled={removing}
      aria-label={t("devices.removeNamed", { name: device.name })}
      onclick={() => void askRemove()}
    >
      {t("devices.remove")}
    </button>
  </div>

  {#if removing}
    <div
      class="confirm"
      role="alertdialog"
      tabindex="-1"
      aria-labelledby="confirm-{device.id}"
      onkeydown={(e) => e.key === "Escape" && void keep()}
    >
      <p id="confirm-{device.id}">{t("devices.removeWarning", { name: device.name })}</p>
      <button type="button" class="danger" disabled={busy} onclick={(e) => void remove(e)}>
        {t("devices.removeYes")}
      </button>
      <button bind:this={keepButton} type="button" onclick={() => void keep()}>
        {t("button.cancel")}
      </button>
    </div>
  {/if}
</li>

<style>
  .card {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: start;
    gap: 0.6rem 1rem;
    background: var(--color-surface);
    border: 1px solid var(--color-border);
    border-radius: 10px;
    padding: 0.9rem 1rem;
  }
  .stale {
    border-style: dashed;
  }
  .icon {
    width: 2.4rem;
    height: 2.4rem;
    fill: none;
    stroke: var(--color-muted);
    stroke-width: 1.4;
    stroke-linecap: round;
  }
  .about p {
    margin: 0.25rem 0 0;
    font-size: 0.9rem;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0.2rem 0.7rem;
  }
  h3 {
    margin: 0;
    font-size: 1.1rem;
    overflow-wrap: anywhere;
    /* A name never changes the direction of what surrounds it. */
    unicode-bidi: isolate;
  }
  .badge {
    border: 1px solid var(--color-warn);
    color: var(--color-warn);
    border-radius: 999px;
    padding: 0 0.55rem;
    font-size: 0.8rem;
  }
  .saved {
    color: var(--color-accent);
    font-size: 0.85rem;
  }
  form {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.4rem;
  }
  form input {
    flex: 1 1 10rem;
    max-width: 18rem;
  }
  form .error {
    flex-basis: 100%;
    font-size: 0.85rem;
  }
  .state {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.3rem;
  }
  /* Told apart by shape as well as colour: full, ringed and hollow. */
  .dot {
    box-sizing: border-box;
    width: 0.7rem;
    height: 0.7rem;
    border-radius: 50%;
    border: 2px solid var(--color-muted);
    margin-right: 0.15rem;
  }
  .connected {
    color: var(--color-accent);
  }
  .connected .dot {
    border-color: var(--color-accent);
    background: var(--color-accent);
  }
  .resting .dot {
    border-color: var(--color-accent);
    background: linear-gradient(90deg, var(--color-accent) 50%, transparent 50%);
  }
  .away,
  .via {
    color: var(--color-muted);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }
  .quit {
    color: var(--color-danger);
  }
  .confirm {
    grid-column: 1 / -1;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
    border-top: 1px solid var(--color-border);
    padding-top: 0.7rem;
  }
  .confirm p {
    flex-basis: 100%;
    margin: 0;
  }
  @media (max-width: 800px) {
    .card {
      grid-template-columns: auto minmax(0, 1fr);
    }
    .actions {
      grid-column: 2;
    }
  }
</style>
