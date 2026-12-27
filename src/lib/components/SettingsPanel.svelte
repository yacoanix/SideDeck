<script lang="ts" module>
  export const SECTIONS = [
    "appearance",
    "connection",
    "behaviour",
    "sensors",
    "backup",
    "updates",
  ] as const;
  export type Section = (typeof SECTIONS)[number];
</script>

<script lang="ts">
  import "#lib/settings.css";
  import BackupSettings from "#lib/components/BackupSettings.svelte";
  import AppearanceSettings from "#lib/components/settings/AppearanceSettings.svelte";
  import BehaviourSettings from "#lib/components/settings/BehaviourSettings.svelte";
  import ConnectionSettings from "#lib/components/settings/ConnectionSettings.svelte";
  import SensorSettings from "#lib/components/settings/SensorSettings.svelte";
  import UpdateSettings from "#lib/components/UpdateSettings.svelte";
  import type { ConfigStore } from "#lib/editor/config-store.svelte.ts";
  import { t } from "#lib/i18n/index.ts";
  import { update } from "#lib/update.svelte.ts";

  let {
    store,
    section = $bindable(),
    onreplaced,
  }: { store: ConfigStore; section: Section; onreplaced: () => Promise<void> } = $props();

  const hasUpdate = $derived(!!update.status?.version);

  function go(name: Section) {
    void store.flush();
    section = name;
    window.scrollTo(0, 0);
  }
</script>

<div class="settings">
  <nav aria-label={t("tab.settings")}>
    {#each SECTIONS as name (name)}
      <button
        type="button"
        aria-current={section === name ? "page" : undefined}
        onclick={() => go(name)}
      >
        {t(`settings.section.${name}`)}
        {#if name === "updates" && hasUpdate}
          <span class="dot" aria-hidden="true"></span>
          <span class="sr-only">{t("settings.section.updates.available")}</span>
        {/if}
      </button>
    {/each}
  </nav>

  <section aria-labelledby="section-title">
    <h2 id="section-title">{t(`settings.section.${section}`)}</h2>
    {#if section === "appearance"}
      <AppearanceSettings {store} />
    {:else if section === "connection"}
      <ConnectionSettings {store} />
    {:else if section === "behaviour"}
      <BehaviourSettings {store} />
    {:else if section === "sensors"}
      <SensorSettings {store} />
    {:else if section === "backup"}
      <BackupSettings
        dirty={store.dirty}
        {onreplaced}
        flush={() => store.flush(true)}
        exclusive={(task) => store.exclusive(task)}
      />
    {:else}
      <UpdateSettings
        checkUpdates={store.view!.checkUpdates}
        note={store.notes.checkUpdates}
        onchange={(checkUpdates) => store.change("checkUpdates", { checkUpdates })}
      />
    {/if}
  </section>
</div>

<style>
  .settings {
    display: grid;
    grid-template-columns: 12rem minmax(0, 1fr);
    gap: 1.5rem;
    align-items: start;
  }
  nav {
    display: grid;
    gap: 0.3rem;
    position: sticky;
    /* Below the window's header, whose height the page publishes. */
    top: var(--top-height, 0px);
  }
  nav button {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    text-align: left;
    border-color: transparent;
    background: transparent;
  }
  nav button[aria-current="page"] {
    color: var(--color-accent);
    border-color: var(--color-accent);
    background: var(--color-surface);
  }
  .dot {
    width: 0.6rem;
    height: 0.6rem;
    border-radius: 50%;
    background: var(--color-accent);
    margin-left: auto;
  }
  section {
    min-width: 0;
    max-width: 54rem;
  }
  h2 {
    margin: 0 0 0.7rem;
    font-size: 1.2rem;
  }
  @media (max-width: 800px) {
    .settings {
      grid-template-columns: minmax(0, 1fr);
      gap: 0.8rem;
    }
    nav {
      display: flex;
      flex-wrap: wrap;
      z-index: 5;
      background: var(--color-bg);
      padding-bottom: 0.4rem;
      border-bottom: 1px solid var(--color-border);
    }
    .dot {
      margin-left: 0;
    }
  }
</style>
