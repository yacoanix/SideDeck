<script lang="ts">
  import { onMount, setContext } from "svelte";
  import {
    type Config,
    getConfig,
    keyNames as fetchKeyNames,
    onPairingRequested,
    saveConfig,
    sensorCatalog,
    type SensorInfo,
    takePairingRequest,
  } from "#lib/api/config.ts";
  import { errorMessage } from "#lib/api/status.ts";
  import DevicesPanel from "#lib/components/DevicesPanel.svelte";
  import PagesEditor from "#lib/components/PagesEditor.svelte";
  import PairingPanel from "#lib/components/PairingPanel.svelte";
  import SettingsPanel from "#lib/components/SettingsPanel.svelte";
  import StatusPanel from "#lib/components/StatusPanel.svelte";
  import UpdateBanner from "#lib/components/UpdateBanner.svelte";
  import { EDITOR_ENV, type EditorEnv } from "#lib/editor/env.ts";
  import { collectPages, validPort } from "#lib/editor/model.ts";
  import { t } from "#lib/i18n/index.ts";

  type Tab = "layout" | "devices" | "settings";

  let tab = $state<Tab>("layout");
  let config = $state<Config | null>(null);
  let saved = $state("");
  let keyNames = $state<string[]>([]);
  let problems = $state<string[]>([]);
  let notice = $state("");
  let saving = $state(false);
  let pairingRequest = $state(0);
  let catalog = $state<SensorInfo[]>([]);

  setContext<EditorEnv>(EDITOR_ENV, {
    get catalog() {
      return catalog;
    },
    get theme() {
      return config?.theme ?? "dark";
    },
  });

  const snapshot = () => JSON.stringify($state.snapshot(config));
  const dirty = $derived(config !== null && snapshot() !== saved);
  const portOk = $derived(config === null || validPort(config.sensors.lhmPort));
  const linkTargets = $derived(config ? collectPages(config.pages) : []);

  async function load() {
    try {
      config = await getConfig();
      saved = snapshot();
      problems = [];
    } catch (e) {
      problems = [errorMessage(e)];
    }
  }

  /** The PC reports every invalid button in one `; `-separated message. */
  function splitProblems(message: string): string[] {
    const body = message.replace(/^configuration error: invalid configuration: /, "");
    return body.split("; ").filter((p) => p.length > 0);
  }

  async function save() {
    if (!config || saving) return;
    saving = true;
    notice = "";
    try {
      config = await saveConfig($state.snapshot(config));
      saved = snapshot();
      problems = [];
      notice = t("editor.saved");
    } catch (e) {
      problems = splitProblems(errorMessage(e));
    } finally {
      saving = false;
    }
  }

  function showPairing() {
    tab = "devices";
    pairingRequest += 1;
  }

  onMount(() => {
    void load();
    void fetchKeyNames()
      .then((names) => (keyNames = names))
      .catch(() => undefined);
    void sensorCatalog()
      .then((list) => (catalog = list))
      .catch((e) => (problems = [errorMessage(e)]));
    void takePairingRequest()
      .then((requested) => requested && showPairing())
      .catch(() => undefined);
    let off: (() => void) | undefined;
    void onPairingRequested(showPairing).then((fn) => (off = fn));
    return () => off?.();
  });
</script>

<main>
  <header>
    <h1>{t("app.title")}</h1>
    <nav>
      {#each ["layout", "devices", "settings"] as const as name (name)}
        <button type="button" class:active={tab === name} onclick={() => (tab = name)}>
          {t(`tab.${name}`)}
        </button>
      {/each}
    </nav>
    <div class="save">
      {#if dirty}<span class="muted">{t("editor.unsaved")}</span>{:else if notice}<span class="ok">
          {notice}
        </span>{/if}
      <button type="button" onclick={load} disabled={!dirty || saving}>{t("editor.revert")}</button>
      <button type="button" class="primary" onclick={save} disabled={!dirty || saving || !portOk}>
        {t("editor.save")}
      </button>
    </div>
  </header>

  <UpdateBanner inSettings={tab === "settings"} />

  {#if problems.length > 0}
    <div class="problems" role="alert">
      <strong>{t("editor.invalid")}</strong>
      <ul>
        {#each problems as problem (problem)}<li>{problem}</li>{/each}
      </ul>
    </div>
  {/if}

  {#if config}
    {#if tab === "layout"}
      <PagesEditor bind:pages={config.pages} depth={0} {linkTargets} {keyNames} />
    {:else if tab === "devices"}
      <PairingPanel request={pairingRequest} />
      <DevicesPanel />
      <StatusPanel />
    {:else}
      <SettingsPanel bind:config {dirty} onreplaced={load} />
    {/if}
  {:else if problems.length === 0}
    <p class="muted">{t("editor.loading")}</p>
  {/if}
</main>

<style>
  :global(body) {
    margin: 0;
    background: var(--color-bg);
    color: var(--color-text);
    font-family: var(--font-sans);
  }
  main {
    padding: 1rem 1.5rem 2rem;
    max-width: 90rem;
    margin: 0 auto;
  }
  header {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.6rem 1.5rem;
    margin-bottom: 1rem;
    border-bottom: 1px solid var(--color-border);
    padding-bottom: 0.8rem;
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
  .save {
    margin-left: auto;
    flex-wrap: wrap;
    justify-content: flex-end;
    white-space: nowrap;
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
  .ok {
    color: var(--color-accent);
  }
  .problems {
    border: 1px solid var(--color-danger);
    border-radius: 8px;
    padding: 0.6rem 1rem;
    margin-bottom: 1rem;
    color: var(--color-danger);
  }
  .problems ul {
    margin: 0.3rem 0 0;
    padding-left: 1.2rem;
  }
</style>
