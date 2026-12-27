<script lang="ts">
  import { THEMES, type Theme } from "#lib/api/config.ts";
  import PagePreview from "#lib/components/PagePreview.svelte";
  import type { ConfigStore } from "#lib/editor/config-store.svelte.ts";
  import { THEME_SAMPLE } from "#lib/editor/preview.ts";
  import { t } from "#lib/i18n/index.ts";
  import SaveNote from "./SaveNote.svelte";
  import SettingRow from "./SettingRow.svelte";

  let { store }: { store: ConfigStore } = $props();
  const view = $derived(store.view!);

  const MIN_BRIGHTNESS = 10;
  const DEFAULT_BRIGHTNESS = 60;
  const BRIGHTNESS_DELAY = 400;
  /** Large bright areas, which wear OLED screens. */
  const BRIGHT: readonly Theme[] = ["classicDay", "hifi"];
</script>

<div class="head">
  <h3 id="theme-title">{t("settings.theme")}</h3>
  <SaveNote note={store.notes.theme} />
</div>
<div class="themes" role="radiogroup" aria-labelledby="theme-title">
  {#each THEMES as theme (theme)}
    <label class="card-choice">
      <span class="thumb">
        <span class="screen"><PagePreview page={THEME_SAMPLE} {theme} /></span>
      </span>
      <input
        type="radio"
        name="theme"
        value={theme}
        checked={view.theme === theme}
        onchange={() => store.change("theme", { theme })}
      />
      <span class="name">{t(`settings.theme.${theme}`)}</span>
      {#if BRIGHT.includes(theme)}
        <span class="badge" title={t("settings.theme.oled")}>
          OLED <span class="sr-only">{t("settings.theme.oled")}</span>
        </span>
      {/if}
    </label>
  {/each}
</div>
<p class="hint foot">{t("settings.theme.hint")}</p>

<div class="card">
  <SettingRow
    title={t("settings.animation")}
    hint={t("settings.animation.hint")}
    note={store.notes.animation}
  >
    <div class="segmented" role="radiogroup" aria-label={t("settings.animation")}>
      {#each ["continuous", "smooth", "off"] as const as mode (mode)}
        <label>
          <input
            type="radio"
            name="animation"
            checked={view.animation === mode}
            onchange={() => store.change("animation", { animation: mode })}
          />
          {t(`settings.animation.${mode}`)}
        </label>
      {/each}
    </div>
  </SettingRow>
  <SettingRow
    title={t("settings.brightness")}
    hint={t("settings.brightness.hint")}
    note={store.notes.brightness}
  >
    <div class="segmented" role="radiogroup" aria-label={t("settings.brightness")}>
      <label>
        <input
          type="radio"
          name="brightness"
          checked={view.panelBrightness == null}
          onchange={() => store.change("brightness", { panelBrightness: null })}
        />
        {t("settings.brightness.own")}
      </label>
      <label>
        <input
          type="radio"
          name="brightness"
          checked={view.panelBrightness != null}
          onchange={() => store.change("brightness", { panelBrightness: DEFAULT_BRIGHTNESS })}
        />
        {t("settings.brightness.fixed")}
      </label>
    </div>
    {#if view.panelBrightness != null}
      <span class="level">
        <input
          type="range"
          min={MIN_BRIGHTNESS}
          max="100"
          step="5"
          aria-label={t("settings.brightness.level")}
          value={view.panelBrightness}
          oninput={(e) =>
            store.change(
              "brightness",
              { panelBrightness: e.currentTarget.valueAsNumber },
              BRIGHTNESS_DELAY,
            )}
          onchange={() => void store.flush()}
        />
        <output>{view.panelBrightness} %</output>
      </span>
    {/if}
  </SettingRow>
</div>

<style>
  .head {
    display: flex;
    align-items: baseline;
    gap: 0.8rem;
  }
  .themes {
    display: grid;
    grid-template-columns: repeat(auto-fill, 154px);
    gap: 0.6rem;
  }
  .card-choice {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    align-content: start;
    gap: 0.2rem 0.4rem;
    border: 2px solid var(--color-border);
    border-radius: 10px;
    background: var(--color-surface);
    padding: 4px;
    cursor: pointer;
    position: relative;
  }
  .card-choice:hover {
    border-color: var(--color-muted);
  }
  .card-choice:has(input:checked) {
    border-color: var(--color-accent);
  }
  .card-choice:has(input:checked) .name {
    color: var(--color-accent);
    font-weight: 600;
  }
  .card-choice:has(input:checked) .name::before {
    content: "✓ ";
  }
  /* The reference tablet screen (1340x800) scaled to the card. */
  .thumb {
    display: block;
    position: relative;
    width: 142px;
    height: 85px;
    overflow: hidden;
    border-radius: 5px;
    pointer-events: none;
  }
  .screen {
    display: block;
    position: relative;
    width: 1340px;
    height: 800px;
    transform: scale(0.10597);
    transform-origin: 0 0;
  }
  .name {
    font-size: 0.85rem;
    padding: 0 0.2rem;
    white-space: nowrap;
  }
  .badge {
    font-size: 0.7rem;
    color: var(--color-warn);
    border: 1px solid var(--color-warn);
    border-radius: 999px;
    padding: 0 0.35rem;
  }
  .foot {
    margin: 0.4rem 0 0.9rem;
  }
  .level {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
  }
  output {
    min-width: 3.2rem;
  }
</style>
