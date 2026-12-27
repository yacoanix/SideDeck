<script lang="ts">
  import { tick } from "svelte";
  import { type MediaKey, type MicMode, type StepKind, pickPath } from "#lib/api/config.ts";
  import {
    type Issue,
    type StepDraft,
    LIMITS,
    MEDIA_KEYS,
    MIC_MODES,
    STEP_KINDS,
    moveItem,
    newStepDraft,
  } from "#lib/editor/model.ts";
  import { type MessageKey, t } from "#lib/i18n/index.ts";
  import AudioDevices from "./AudioDevices.svelte";
  import ComboBuilder from "./ComboBuilder.svelte";

  let {
    steps = $bindable(),
    keyNames,
    issues,
  }: { steps: StepDraft[]; keyNames: string[]; issues: Issue[] } = $props();

  let newKind = $state<StepKind>("keys");
  let addButton = $state<HTMLButtonElement>();

  const kindKey = (kind: StepKind): MessageKey =>
    kind === "delay" ? "macro.kind.delay" : `action.kind.${kind}`;
  const mediaKey = (key: MediaKey): MessageKey => `action.media.${key}`;
  const micKey = (mode: MicMode): MessageKey => `action.mic.${mode}`;

  /** Focus would be lost when the list is redrawn; keep it where the keyboard user was. */
  async function focus(...ids: string[]) {
    await tick();
    for (const id of ids) {
      const el = document.getElementById(id);
      if (el instanceof HTMLButtonElement && !el.disabled) return el.focus();
    }
    addButton?.focus();
  }

  function move(index: number, by: -1 | 1) {
    const { key } = steps[index];
    steps = moveItem(steps, index, index + by);
    const [same, other] = by < 0 ? ["up", "down"] : ["down", "up"];
    void focus(`${key}-${same}`, `${key}-${other}`);
  }

  function remove(index: number) {
    steps = steps.filter((_, i) => i !== index);
    const next = steps[Math.min(index, steps.length - 1)];
    void focus(...(next ? [`${next.key}-remove`] : []));
  }

  async function browse(folder: boolean, set: (path: string) => void) {
    try {
      const path = await pickPath(folder);
      if (path) set(path);
    } catch {
      // The dialog failing is not worth interrupting the form for.
    }
  }
</script>

<div class="macro">
  <p class="muted small">{t("macro.hint")}</p>
  <ol>
    {#each steps as step, i (step.key)}
      <li>
        <div class="row head">
          <strong>{t("macro.step", { n: i + 1 })}</strong>
          <select
            class="grow"
            bind:value={step.kind}
            aria-label={t("macro.stepKind", { n: i + 1 })}
          >
            {#each STEP_KINDS as k (k)}<option value={k}>{t(kindKey(k))}</option>{/each}
          </select>
          <button
            type="button"
            id={`${step.key}-up`}
            aria-label={t("macro.up", { n: i + 1 })}
            disabled={i === 0}
            onclick={() => move(i, -1)}
          >
            ↑
          </button>
          <button
            type="button"
            id={`${step.key}-down`}
            aria-label={t("macro.down", { n: i + 1 })}
            disabled={i === steps.length - 1}
            onclick={() => move(i, 1)}
          >
            ↓
          </button>
          <button
            type="button"
            id={`${step.key}-remove`}
            class="danger"
            aria-label={t("macro.remove", { n: i + 1 })}
            onclick={() => remove(i)}
          >
            ×
          </button>
        </div>

        {#if step.kind === "keys"}
          <ComboBuilder bind:combo={step.combo} {keyNames} invalid={[]} />
        {:else if step.kind === "text"}
          <label>
            {t("action.text.label")}
            <textarea bind:value={step.text} rows="3"></textarea>
          </label>
        {:else if step.kind === "media"}
          <label>
            {t("action.media.key")}
            <select bind:value={step.media}>
              {#each MEDIA_KEYS as key (key)}<option value={key}>{t(mediaKey(key))}</option>{/each}
            </select>
          </label>
        {:else if step.kind === "micMute"}
          <label>
            {t("action.mic.mode")}
            <select bind:value={step.mic}>
              {#each MIC_MODES as mode (mode)}<option value={mode}>{t(micKey(mode))}</option>{/each}
            </select>
          </label>
        {:else if step.kind === "volume"}
          <label>
            {t("action.volume.level", { level: step.level })}
            <input type="range" min="0" max={LIMITS.maxLevel} bind:value={step.level} />
          </label>
          <p class="muted small">{t("action.volume.hint")}</p>
        {:else if step.kind === "audioOutput"}
          <AudioDevices bind:devices={step.devices} />
        {:else if step.kind === "launch"}
          <label>
            {t("action.launch.target")}
            <span class="row">
              <input class="grow" bind:value={step.target} />
              <button type="button" onclick={() => browse(false, (p) => (step.target = p))}>
                {t("action.browse")}
              </button>
            </span>
          </label>
          <label>
            {t("action.launch.args")}
            <textarea bind:value={step.args} rows="2" placeholder={t("action.launch.argsHint")}
            ></textarea>
          </label>
          <label>
            {t("action.launch.cwd")}
            <span class="row">
              <input class="grow" bind:value={step.cwd} />
              <button type="button" onclick={() => browse(true, (p) => (step.cwd = p))}>
                {t("action.browse")}
              </button>
            </span>
          </label>
        {:else}
          <label>
            {t("macro.delay")}
            <input
              type="number"
              min={LIMITS.minDelay}
              max={LIMITS.maxDelay}
              step="10"
              bind:value={step.ms}
            />
          </label>
        {/if}

        {#each issues.filter((issue) => issue.step === i) as issue (issue.message)}
          <p class="error">{t(issue.message)}</p>
        {/each}
      </li>
    {:else}
      <li class="muted">{t("macro.empty")}</li>
    {/each}
  </ol>
  <div class="row">
    <select class="grow" bind:value={newKind} aria-label={t("macro.newKind")}>
      {#each STEP_KINDS as k (k)}<option value={k}>{t(kindKey(k))}</option>{/each}
    </select>
    <button
      type="button"
      bind:this={addButton}
      disabled={steps.length >= LIMITS.macroSteps}
      onclick={() => (steps = [...steps, newStepDraft(newKind)])}
    >
      + {t("macro.add")}
    </button>
  </div>
  {#each issues.filter((issue) => issue.field === "steps" && issue.step === undefined) as issue (issue.message)}
    <p class="error">{t(issue.message)}</p>
  {/each}
</div>

<style>
  .macro,
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.5rem;
  }
  ol {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.6rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li:not(.muted) {
    padding: 0.6rem;
    border: 1px solid var(--color-border);
    border-radius: 6px;
  }
  label {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.25rem;
    color: var(--color-muted);
    font-size: 0.85rem;
  }
  input,
  select,
  textarea {
    color: var(--color-text);
  }
  .row {
    display: flex;
    gap: 0.4rem;
    align-items: center;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .small {
    margin: 0;
    font-size: 0.8rem;
  }
  .muted {
    color: var(--color-muted);
  }
  .error {
    margin: 0;
    color: var(--color-danger);
    font-size: 0.85rem;
  }
</style>
