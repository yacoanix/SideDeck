<script lang="ts">
  import { onMount, setContext, tick, untrack } from "svelte";
  import {
    closeEditor,
    getConfig,
    keyNames as fetchKeyNames,
    onEditorClosing,
    onPairingRequested,
    sensorCatalog,
    type SensorInfo,
    takePairingRequest,
  } from "#lib/api/config.ts";
  import { errorMessage } from "#lib/api/status.ts";
  import DevicesView from "#lib/components/devices/DevicesView.svelte";
  import PagesEditor from "#lib/components/PagesEditor.svelte";
  import SettingsPanel, { type Section } from "#lib/components/SettingsPanel.svelte";
  import UpdateBanner from "#lib/components/UpdateBanner.svelte";
  import { ConfigStore } from "#lib/editor/config-store.svelte.ts";
  import { EDITOR_ENV, type EditorEnv } from "#lib/editor/env.ts";
  import { historyKey, typingField } from "#lib/editor/keys.ts";
  import { collectPages } from "#lib/editor/model.ts";
  import { t } from "#lib/i18n/index.ts";
  import { setBeforeInstall, UPDATE_SECTION_ID } from "#lib/update.svelte.ts";

  type Tab = "layout" | "devices" | "settings";

  let tab = $state<Tab>("layout");
  let section = $state<Section>("appearance");
  /** Every change is stored by itself: there is no Save button. */
  const store = new ConfigStore();
  let keyNames = $state<string[]>([]);
  let loadError = $state("");
  let catalog = $state<SensorInfo[]>([]);
  let pairingWanted = $state(false);
  let topHeight = $state(0);

  setContext<EditorEnv>(EDITOR_ENV, {
    get catalog() {
      return catalog;
    },
    get theme() {
      return store.view?.theme ?? "dark";
    },
    store,
  });

  const linkTargets = $derived(collectPages(store.pages));
  /** The PC reports every invalid button in one `; `-separated message. */
  const problems = $derived(
    store.status.kind === "error"
      ? store.status.message
          .replace(/^configuration error: invalid configuration: /, "")
          .split("; ")
          .filter((p) => p.length > 0)
      : [],
  );

  // Whatever changes the pages, they are stored.
  $effect(() => {
    void JSON.stringify(store.pages);
    untrack(() => store.pagesChanged(typingField(document.activeElement)));
  });

  async function load() {
    try {
      store.load(await getConfig());
      loadError = "";
    } catch (e) {
      loadError = errorMessage(e);
    }
  }

  function go(next: Tab) {
    tab = next;
    void store.flush();
  }

  function showPairing() {
    go("devices");
    pairingWanted = true;
  }

  function showConnection() {
    go("settings");
    section = "connection";
    window.scrollTo(0, 0);
  }

  async function showUpdate() {
    go("settings");
    section = "updates";
    await tick();
    window.scrollTo(0, 0);
    document.getElementById(UPDATE_SECTION_ID)?.focus({ preventScroll: true });
  }

  function keydown(event: KeyboardEvent) {
    const target = event.target;
    if (event.key === "Enter" && target instanceof HTMLInputElement) store.seal();
    if (tab !== "layout") return;
    const action = historyKey(event, target);
    if (!action) return;
    event.preventDefault();
    store[action]();
  }

  onMount(() => {
    void load();
    void fetchKeyNames()
      .then((names) => (keyNames = names))
      .catch(() => undefined);
    void sensorCatalog()
      .then((list) => (catalog = list))
      .catch((e) => (loadError = errorMessage(e)));
    void takePairingRequest()
      .then((requested) => requested && showPairing())
      .catch(() => undefined);
    // An update restarts the app: nothing may be left behind.
    setBeforeInstall(async () => {
      await store.flush(true);
      return !store.dirty;
    });
    const unlisten: (() => void)[] = [];
    void onPairingRequested(showPairing).then((fn) => unlisten.push(fn));
    void onEditorClosing(() => {
      void store
        .flush(true)
        .catch(() => undefined)
        .then(closeEditor);
    }).then((fn) => unlisten.push(fn));
    return () => unlisten.forEach((off) => off());
  });
</script>

<svelte:window onkeydown={keydown} onblur={() => void store.flush()} />
<svelte:document onvisibilitychange={() => document.hidden && void store.flush()} />

<main style:--top-height="{topHeight}px" onfocusout={(e) => typingField(e.target) && store.seal()}>
  <div class="top" bind:offsetHeight={topHeight}>
    <header>
      <h1>{t("app.title")}</h1>
      <nav>
        {#each ["layout", "devices", "settings"] as const as name (name)}
          <button type="button" class:active={tab === name} onclick={() => go(name)}>
            {t(`tab.${name}`)}
          </button>
        {/each}
      </nav>
      <div class="tools">
        <span class="state" aria-live="polite">
          {#if store.status.kind === "saving"}
            <span class="muted">{t("editor.saving")}</span>
          {:else if store.status.kind === "saved"}
            <span class="ok">✓ {t("editor.saved")}</span>
          {:else if store.status.kind === "error"}
            <span class="error">{t("editor.notSaved")}</span>
          {/if}
        </span>
        {#if tab === "layout"}
          <button
            type="button"
            title="Ctrl+Z"
            onclick={() => store.undo()}
            disabled={!store.canUndo}
          >
            ↶ {t("editor.undo")}
          </button>
          <button
            type="button"
            title="Ctrl+Y"
            onclick={() => store.redo()}
            disabled={!store.canRedo}
          >
            ↷ {t("editor.redo")}
          </button>
        {/if}
      </div>
    </header>

    <UpdateBanner
      inSettings={tab === "settings"}
      inSection={tab === "settings" && section === "updates"}
      onshow={() => void showUpdate()}
    />

    {#if problems.length > 0}
      <div class="problems" role="alert">
        <div class="problems-head">
          <strong>{t("editor.failed")}</strong>
          <button type="button" onclick={() => store.retry()}>{t("editor.retry")}</button>
        </div>
        <ul>
          {#each problems as problem (problem)}<li>{problem}</li>{/each}
        </ul>
      </div>
    {/if}
  </div>

  {#if loadError}<p class="error" role="alert">{t("error.generic", { message: loadError })}</p>{/if}

  {#if store.saved}
    {#if tab === "layout"}
      <PagesEditor bind:pages={store.pages} depth={0} {linkTargets} {keyNames} />
    {:else if tab === "devices"}
      <DevicesView
        usbWanted={store.view!.adbAutoReverse}
        bind:wanted={pairingWanted}
        onconnection={showConnection}
      />
    {:else}
      <SettingsPanel {store} bind:section onreplaced={load} />
    {/if}
  {:else if !loadError}
    <p class="muted">{t("editor.loading")}</p>
  {/if}

  <div class="toast-area" role="status">
    {#if store.showDeleted}
      <div class="toast">
        <span>{t("editor.deleted")}</span>
        <button type="button" class="primary" onclick={() => store.undo()}>
          {t("editor.undo")}
        </button>
      </div>
    {/if}
  </div>
</main>

<style>
  :global(body) {
    margin: 0;
    background: var(--color-bg);
    color: var(--color-text);
    font-family: var(--font-sans);
  }
  main {
    padding: 0 1.5rem 2rem;
    max-width: 90rem;
    margin: 0 auto;
  }
  /* Stays in sight however far the page is scrolled; opaque so nothing shows through. */
  .top {
    position: sticky;
    top: 0;
    z-index: 20;
    background: var(--color-bg);
    padding-top: 0.8rem;
    padding-bottom: 0.1rem;
  }
  header {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.6rem 1.5rem;
    margin-bottom: 0.8rem;
    border-bottom: 1px solid var(--color-border);
    padding-bottom: 0.7rem;
  }
  h1 {
    margin: 0;
    font-size: 1.4rem;
  }
  nav {
    display: flex;
    gap: 0.4rem;
    flex: 1;
  }
  /* As tall as a button, so the header does not move between tabs. */
  .tools {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-height: 2.35rem;
    white-space: nowrap;
  }
  .state {
    margin-right: 0.5rem;
    font-size: 0.9rem;
  }
  .ok {
    color: var(--color-accent);
  }
  .problems {
    border: 1px solid var(--color-danger);
    border-radius: 8px;
    padding: 0.6rem 1rem;
    margin-bottom: 0.8rem;
    max-height: 30vh;
    overflow: auto;
    color: var(--color-danger);
  }
  .problems-head {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
  }
  .problems ul {
    margin: 0.3rem 0 0;
    padding-left: 1.2rem;
    overflow-wrap: anywhere;
  }
  .toast-area {
    position: fixed;
    bottom: 1rem;
    left: 50%;
    transform: translateX(-50%);
    z-index: 30;
  }
  .toast {
    display: flex;
    align-items: center;
    gap: 1rem;
    background: var(--color-surface);
    border: 1px solid var(--color-accent);
    border-radius: 8px;
    padding: 0.5rem 0.5rem 0.5rem 1rem;
    white-space: nowrap;
  }
</style>
