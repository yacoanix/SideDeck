<script lang="ts">
  /* Properties of the selected indicator. Changes apply at once to the draft config; a value the
   * PC would refuse or alter stays in the form, with its error, until fixed. */
  import type {
    Indicator,
    IndicatorStyle,
    LoadMode,
    Orientation,
    SensorId,
    SensorInfo,
    SensorKind,
  } from "#lib/api/config.ts";
  import { getContext } from "svelte";
  import { EDITOR_ENV, type EditorEnv } from "#lib/editor/env.ts";
  import {
    INDICATOR_LIMITS,
    INDICATOR_STYLES,
    LOAD_MODES,
    SENSOR_GROUPS,
    SWATCHES,
    THEME_ACCENTS,
    type IndicatorField,
    findSensor,
    indicatorIssues,
    normalizeIndicator,
    sensorKindOf,
    sensorsOfKind,
    takesLoad,
    takesOrientation,
    takesRange,
    takesSecondary,
    takesSubtitle,
    withSensor,
  } from "#lib/editor/indicator.ts";
  import type { Rect } from "#lib/editor/layout.ts";
  import { t } from "#lib/i18n/index.ts";

  let {
    indicator,
    catalog,
    onchange,
    onstyle,
    onrect,
    onduplicate,
    onremove,
  }: {
    indicator: Indicator;
    catalog: SensorInfo[];
    onchange: (next: Indicator) => void;
    onstyle: (style: IndicatorStyle) => void;
    onrect: (rect: Rect) => void;
    onduplicate: () => void;
    onremove: () => void;
  } = $props();

  const env = getContext<EditorEnv>(EDITOR_ENV);

  // Holds the edited values only while they are invalid.
  let pending = $state<Indicator | null>(null);
  const shown = $derived<Indicator>(
    pending
      ? { ...pending, x: indicator.x, y: indicator.y, w: indicator.w, h: indicator.h }
      : indicator,
  );
  const issues = $derived(indicatorIssues(shown, catalog));

  function edit(next: Indicator) {
    const normal = normalizeIndicator(next);
    if (indicatorIssues(normal, catalog).length === 0) {
      pending = null;
      onchange(normal);
    } else {
      pending = normal;
    }
  }
  const patch = (part: Partial<Indicator>) => edit({ ...shown, ...part });

  function pickSensor(id: string) {
    const info = findSensor(catalog, id as SensorId);
    if (info) edit(withSensor(shown, info));
  }

  const optional = (value: string): SensorId | null => (value === "" ? null : (value as SensorId));
  const numberText = (v: number | null | undefined) =>
    v != null && Number.isFinite(v) ? String(v) : "";

  function toggleZone(key: "warnFrom" | "redFrom", on: boolean) {
    const range = shown.max - shown.min;
    const at = (f: number) => Math.round((shown.min + range * f) * 10) / 10;
    let value: number | null = null;
    if (on) {
      value =
        key === "redFrom"
          ? at(0.85)
          : shown.redFrom != null
            ? Math.max(shown.min, Math.round((shown.redFrom - range * 0.1) * 10) / 10)
            : at(0.7);
    }
    patch({ [key]: value });
  }

  function setLoad(mode: LoadMode | null) {
    if (mode === null) return patch({ load: null });
    const sensor = shown.load?.sensor ?? (shown.sensor.startsWith("cpu") ? "cpu.load" : "gpu.load");
    patch({ load: { mode, sensor } });
  }

  const ORIENTATIONS: readonly Orientation[] = ["horizontal", "vertical"];
  const has = (field: IndicatorField) => issues.some((i) => i.field === field);
  const stepRect = (dx: number, dy: number, dw: number, dh: number) =>
    onrect({
      x: indicator.x + dx,
      y: indicator.y + dy,
      w: indicator.w + dw,
      h: indicator.h + dh,
    });
</script>

{#snippet options(kind: SensorKind, current: SensorId | null | undefined)}
  {#each SENSOR_GROUPS as group (group)}
    {@const list = sensorsOfKind(catalog, kind).filter((s) => s.group === group)}
    {#if list.length > 0}
      <optgroup label={t(`group.${group}`)}>
        {#each list as s (s.id)}
          <option value={s.id} selected={s.id === current} disabled={!s.available}>
            {s.available
              ? t(`sensor.${s.id}`)
              : t("indicator.unavailable", { name: t(`sensor.${s.id}`) })}
          </option>
        {/each}
      </optgroup>
    {/if}
  {/each}
{/snippet}

<section class="form" aria-label={t("indicator.title")}>
  <h3>{t("indicator.title")}: {shown.label || t(`style.${shown.style}`)}</h3>

  <label>
    {t("indicator.style")}
    <select
      value={shown.style}
      onchange={(e) => {
        pending = null;
        onstyle(e.currentTarget.value as IndicatorStyle);
        e.currentTarget.value = indicator.style;
      }}
    >
      {#each INDICATOR_STYLES as style (style)}
        <option value={style}>{t(`style.${style}`)}</option>
      {/each}
    </select>
  </label>

  <label>
    {t("indicator.sensor")}
    <select value={shown.sensor} onchange={(e) => pickSensor(e.currentTarget.value)}>
      {@render options(sensorKindOf(shown.style), shown.sensor)}
    </select>
  </label>
  {#if findSensor(catalog, shown.sensor)?.available === false}
    <p class="muted small">{t("indicator.unavailableHint")}</p>
  {/if}

  <div class="two">
    <label>
      {t("indicator.label")}
      <input
        value={shown.label}
        maxlength={INDICATOR_LIMITS.label}
        aria-invalid={has("label")}
        oninput={(e) => patch({ label: e.currentTarget.value })}
      />
    </label>
    {#if takesRange(shown.style)}
      <label>
        {t("indicator.unit")}
        <input
          value={shown.unit}
          maxlength={INDICATOR_LIMITS.unit}
          aria-invalid={has("unit")}
          oninput={(e) => patch({ unit: e.currentTarget.value })}
        />
      </label>
    {/if}
  </div>

  {#if takesRange(shown.style)}
    <div class="two">
      <label>
        {t("indicator.min")}
        <input
          type="number"
          step="any"
          value={numberText(shown.min)}
          aria-invalid={has("range")}
          onchange={(e) => patch({ min: e.currentTarget.valueAsNumber })}
        />
      </label>
      <label>
        {t("indicator.max")}
        <input
          type="number"
          step="any"
          value={numberText(shown.max)}
          aria-invalid={has("range")}
          onchange={(e) => patch({ max: e.currentTarget.valueAsNumber })}
        />
      </label>
    </div>

    <fieldset>
      <legend>{t("indicator.zones")}</legend>
      {#each ["warnFrom", "redFrom"] as const as key (key)}
        {@const name = key === "warnFrom" ? t("indicator.warnFrom") : t("indicator.redFrom")}
        <div class="zone">
          <label class="check">
            <input
              type="checkbox"
              checked={shown[key] != null}
              onchange={(e) => toggleZone(key, e.currentTarget.checked)}
            />
            {name}
          </label>
          <input
            type="number"
            step="any"
            aria-label={name}
            aria-invalid={has(key === "warnFrom" ? "warn" : "red")}
            disabled={shown[key] == null}
            value={numberText(shown[key])}
            onchange={(e) => patch({ [key]: e.currentTarget.valueAsNumber })}
          />
        </div>
      {/each}
    </fieldset>
  {/if}

  <fieldset>
    <legend>{t("indicator.color")}</legend>
    <div class="swatches">
      <button
        type="button"
        class="swatch"
        style:background={THEME_ACCENTS[env.theme]}
        aria-label={t("indicator.color.theme")}
        title={t("indicator.color.theme")}
        aria-pressed={shown.color == null}
        onclick={() => patch({ color: null })}
      ></button>
      {#each SWATCHES as color (color)}
        <button
          type="button"
          class="swatch"
          style:background={color}
          aria-label={color}
          aria-pressed={shown.color === color}
          onclick={() => patch({ color })}
        ></button>
      {/each}
      <input
        type="color"
        aria-label={t("indicator.color.custom")}
        value={shown.color?.length === 7 ? shown.color : "#808080"}
        onchange={(e) => patch({ color: e.currentTarget.value })}
      />
    </div>
  </fieldset>

  {#if takesOrientation(shown.style)}
    <fieldset>
      <legend>{t("indicator.orientation")}</legend>
      <div class="segments">
        {#each ORIENTATIONS as o (o)}
          <button
            type="button"
            class:active={shown.orientation === o}
            aria-pressed={shown.orientation === o}
            onclick={() => patch({ orientation: o })}
          >
            {t(`indicator.orientation.${o}`)}
          </button>
        {/each}
      </div>
    </fieldset>
  {/if}

  {#if takesLoad(shown.style)}
    <fieldset>
      <legend>{t("indicator.load")}</legend>
      <div class="segments">
        {#each LOAD_MODES as mode (mode)}
          <button
            type="button"
            class:active={shown.load?.mode === mode}
            aria-pressed={shown.load?.mode === mode}
            onclick={() => setLoad(mode)}
          >
            {t(`indicator.load.${mode}`)}
          </button>
        {/each}
        <button
          type="button"
          class:active={!shown.load}
          aria-pressed={!shown.load}
          onclick={() => setLoad(null)}
        >
          {t("indicator.load.none")}
        </button>
      </div>
      {#if shown.load}
        <label>
          {t("indicator.loadSensor")}
          <select
            value={shown.load.sensor}
            onchange={(e) =>
              shown.load &&
              patch({ load: { mode: shown.load.mode, sensor: e.currentTarget.value as SensorId } })}
          >
            {@render options("num", shown.load.sensor)}
          </select>
        </label>
      {/if}
    </fieldset>
  {/if}

  {#if takesSecondary(shown.style)}
    <label>
      {t("indicator.secondary")}
      <select
        value={shown.secondary ?? ""}
        onchange={(e) => patch({ secondary: optional(e.currentTarget.value) })}
      >
        <option value="">{t("indicator.none")}</option>
        {@render options("num", shown.secondary)}
      </select>
    </label>
  {/if}

  {#if takesSubtitle(shown.style)}
    <label>
      {t("indicator.subtitle")}
      <select
        value={shown.subtitle ?? ""}
        onchange={(e) => patch({ subtitle: optional(e.currentTarget.value) })}
      >
        <option value="">{t("indicator.none")}</option>
        {@render options("text", shown.subtitle)}
      </select>
    </label>
  {/if}

  {#if issues.length > 0}
    <div role="alert">
      {#each issues as issue (`${issue.field}:${issue.message}`)}
        <p class="error">{t(issue.message)}</p>
      {/each}
      {#if pending}<p class="error">{t("indicator.notApplied")}</p>{/if}
    </div>
  {/if}

  <fieldset>
    <legend>{t("indicator.position")}</legend>
    <div class="nudges">
      {#each [["←", "indicator.moveLeft", -1, 0, 0, 0], ["→", "indicator.moveRight", 1, 0, 0, 0], ["↑", "indicator.moveUp", 0, -1, 0, 0], ["↓", "indicator.moveDown", 0, 1, 0, 0]] as const as [text, name, dx, dy, dw, dh] (name)}
        <button
          type="button"
          aria-label={t(name)}
          title={t(name)}
          onclick={() => stepRect(dx, dy, dw, dh)}
        >
          {text}
        </button>
      {/each}
    </div>
    <div class="nudges">
      {#each [["W−", "indicator.narrower", 0, 0, -1, 0], ["W+", "indicator.wider", 0, 0, 1, 0], ["H−", "indicator.shorter", 0, 0, 0, -1], ["H+", "indicator.taller", 0, 0, 0, 1]] as const as [text, name, dx, dy, dw, dh] (name)}
        <button
          type="button"
          aria-label={t(name)}
          title={t(name)}
          onclick={() => stepRect(dx, dy, dw, dh)}
        >
          {text}
        </button>
      {/each}
    </div>
    <p class="muted small">
      {t("indicator.cells", {
        x: indicator.x + 1,
        y: indicator.y + 1,
        w: indicator.w,
        h: indicator.h,
      })}
    </p>
  </fieldset>

  <div class="actions">
    <button type="button" onclick={onduplicate}>{t("indicator.duplicate")}</button>
    <button type="button" class="danger" onclick={onremove}>{t("indicator.delete")}</button>
  </div>
  <p class="muted small">{t("indicator.displayOnly")}</p>
</section>

<style>
  .form {
    display: grid;
    gap: 0.6rem;
    padding: 1rem;
    background: var(--color-surface);
    border: 1px solid var(--color-border);
    border-radius: 8px;
  }
  h3 {
    margin: 0;
    color: var(--color-accent);
    overflow-wrap: anywhere;
  }
  label {
    display: grid;
    gap: 0.25rem;
    color: var(--color-muted);
    font-size: 0.85rem;
    min-width: 0;
  }
  input,
  select {
    color: var(--color-text);
    width: 100%;
    box-sizing: border-box;
  }
  input[aria-invalid="true"] {
    border-color: var(--color-danger);
  }
  fieldset {
    display: grid;
    gap: 0.4rem;
    border: 0;
    padding: 0;
    margin: 0;
    min-width: 0;
  }
  legend {
    color: var(--color-muted);
    font-size: 0.85rem;
    padding: 0;
    margin-bottom: 0.25rem;
  }
  .two {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0.5rem;
  }
  .zone {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 5.5rem;
    gap: 0.5rem;
    align-items: center;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    color: var(--color-text);
  }
  .check input {
    width: auto;
    accent-color: var(--color-accent);
  }
  .swatches,
  .segments,
  .nudges,
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
    align-items: center;
  }
  button.swatch {
    width: 1.7rem;
    height: 1.7rem;
    padding: 0;
    border: 2px solid var(--color-border);
  }
  button.swatch[aria-pressed="true"] {
    border-color: var(--color-text);
  }
  input[type="color"] {
    width: 2.4rem;
  }
  .error {
    margin: 0;
    color: var(--color-danger);
    font-size: 0.85rem;
  }
  .muted {
    color: var(--color-muted);
    margin: 0;
  }
  .small {
    font-size: 0.8rem;
  }
</style>
