<script lang="ts">
  import { getContext, onDestroy, onMount, untrack } from "svelte";
  import {
    type Action,
    type ActionKind,
    type AudioDevice,
    type Button,
    type KeyCheck,
    type MediaKey,
    type MicMode,
    type Page,
    type SystemCommand,
    pickPath,
    validateKeys,
  } from "#lib/api/config.ts";
  import { EDITOR_ENV, type EditorEnv } from "#lib/editor/env.ts";
  import {
    ACTION_KINDS,
    LIMITS,
    MEDIA_KEYS,
    MIC_MODES,
    type Field,
    type PageRef,
    type StepDraft,
    SYSTEM_COMMANDS,
    alwaysConfirms,
    buttonIssues,
    canConfirm,
    charCount,
    joinArgs,
    liveFolderPages,
    newPage,
    parseArgs,
    tidyButton,
    toStep,
    toStepDraft,
    validColor,
  } from "#lib/editor/model.ts";
  import { type MessageKey, t } from "#lib/i18n/index.ts";
  import AudioDevices from "./AudioDevices.svelte";
  import ComboBuilder from "./ComboBuilder.svelte";
  import ImagePicker from "./ImagePicker.svelte";
  import MacroEditor from "./MacroEditor.svelte";
  import PagesEditor from "./PagesEditor.svelte";

  let {
    button,
    isNew,
    depth,
    linkTargets,
    keyNames,
    place,
    local = false,
    onapply,
    onremove,
    onduplicate,
    onclose,
    onfolder,
  }: {
    button: Button;
    isNew: boolean;
    depth: number;
    linkTargets: PageRef[];
    keyNames: string[];
    /** The page of the button, and the cell a new one goes to. */
    place: { pageId: string; x?: number; y?: number };
    /** The pages being edited are not in the config yet (inside a folder being created). */
    local?: boolean;
    /** Stores the button: replaces it, or adds it when new. `done`: the user asked for it here,
     * as opposed to having moved elsewhere. */
    onapply: (button: Button, done: boolean, at: { pageId: string; x: number; y: number }) => void;
    onremove: () => void;
    /** Copies the button as it is applied; only offered for buttons of the page. */
    onduplicate?: () => void;
    onclose: () => void;
    /** Replaces the pages of a folder button that is already in the config. */
    onfolder?: (id: string, pages: Page[]) => void;
  } = $props();

  const env = getContext<EditorEnv>(EDITOR_ENV);

  const kindKey = (kind: ActionKind): MessageKey => `action.kind.${kind}`;
  const mediaKey = (key: MediaKey): MessageKey => `action.media.${key}`;
  const micKey = (mode: MicMode): MessageKey => `action.mic.${mode}`;
  const commandKey = (command: SystemCommand): MessageKey => `action.system.${command}`;

  // The form edits a copy. Name, icon, color, picture and confirmation of an existing button are
  // stored as they change; what it does only with "Done", Enter or when the form is left, so that
  // a half typed command never goes live. An incomplete form waits as an unfinished draft.
  const initial = untrack(() => button);
  const at = untrack(() => ({ pageId: place.pageId, x: place.x ?? 0, y: place.y ?? 0 }));
  // Also called after the form is gone, when its props can no longer be read.
  const emit = untrack(() => onapply);
  const emitKey = (button: Button, done: boolean) => emit(button, done, at);
  const revision = untrack(() => env.store.revision);
  /** Everything the form holds, as kept for an unfinished button. */
  interface Fields {
    label: string;
    icon: string;
    color: string;
    image: string;
    kind: ActionKind | "none";
    target: string;
    args: string;
    cwd: string;
    combo: string[];
    media: MediaKey;
    mic: MicMode;
    level: number;
    devices: AudioDevice[];
    folderPages: Page[];
    pageId: string;
    text: string;
    command: SystemCommand;
    steps: StepDraft[];
    confirm: boolean;
  }
  /** What an earlier visit left unfinished. */
  const kept = untrack(() => env.store.unfinished[initial.id]?.fields as Fields | undefined);
  const start: Action | null = initial.action ? $state.snapshot(initial.action) : null;

  let label = $state(kept?.label ?? initial.label);
  let icon = $state(kept?.icon ?? initial.icon ?? "");
  let color = $state(kept?.color ?? initial.color ?? "");
  let image = $state(kept?.image ?? initial.image ?? "");
  let picker = $state<ImagePicker>();
  let kind = $state<ActionKind | "none">(kept?.kind ?? start?.kind ?? "none");
  let target = $state(kept?.target ?? (start?.kind === "launch" ? start.target : ""));
  let args = $state(kept?.args ?? (start?.kind === "launch" ? joinArgs(start.args) : ""));
  let cwd = $state(kept?.cwd ?? (start?.kind === "launch" ? (start.cwd ?? "") : ""));
  let combo = $state<string[]>(kept?.combo ?? (start?.kind === "keys" ? [...start.combo] : []));
  let media = $state<MediaKey>(kept?.media ?? (start?.kind === "media" ? start.key : "playPause"));
  let mic = $state<MicMode>(kept?.mic ?? (start?.kind === "micMute" ? start.mode : "toggle"));
  let level = $state(kept?.level ?? (start?.kind === "volume" ? start.level : 50));
  let devices = $state<AudioDevice[]>(
    kept?.devices ?? (start?.kind === "audioOutput" ? start.devices : []),
  );
  let folderPages = $state<Page[]>(
    kept?.folderPages ?? (start?.kind === "folder" ? start.pages : []),
  );
  let pageId = $state(
    kept?.pageId ??
      (start?.kind === "openPage" ? start.pageId : untrack(() => linkTargets[0]?.id ?? "")),
  );

  let text = $state(kept?.text ?? (start?.kind === "text" ? start.text : ""));
  let command = $state<SystemCommand>(
    kept?.command ?? (start?.kind === "system" ? start.command : "lock"),
  );
  let steps = $state<StepDraft[]>(
    kept?.steps ?? (start?.kind === "macro" ? start.steps.map(toStepDraft) : []),
  );
  let confirm = $state(kept?.confirm ?? initial.confirm ?? false);

  // Changes inside a folder of the config apply at once, like those of any other page.
  const live = $derived(button?.id === initial.id ? liveFolderPages(button, isNew) : null);
  const insidePages = $derived(live ?? folderPages);
  function setInsidePages(pages: Page[]) {
    if (live) onfolder?.(initial.id, pages);
    else folderPages = pages;
  }

  /** A folder starts with one empty page so there is something to edit. */
  function ensureFolderPage() {
    if (kind === "folder" && folderPages.length === 0) folderPages = [newPage("1")];
  }

  function buildAction(): Action | null {
    switch (kind) {
      case "none":
        return null;
      case "launch":
        return {
          kind,
          target: target.trim(),
          args: parseArgs(args),
          cwd: cwd.trim() === "" ? null : cwd.trim(),
        };
      case "keys":
        return { kind, combo: [...combo] };
      case "media":
        return { kind, key: media };
      case "micMute":
        return { kind, mode: mic };
      case "volume":
        return { kind, level };
      case "audioOutput":
        return { kind, devices: $state.snapshot(devices) };
      case "folder":
        return { kind, pages: $state.snapshot(insidePages) };
      case "openPage":
        return { kind, pageId };
      case "text":
        return { kind, text };
      case "system":
        return { kind, command };
      case "macro":
        return { kind, steps: steps.map(toStep) };
    }
  }

  const built = $derived<Button>({
    id: initial.id,
    label,
    icon,
    image,
    color,
    confirm,
    action: buildAction(),
  });

  const pageIds = $derived(new Set(linkTargets.map((p) => p.id)));
  const issues = $derived(buttonIssues({ button: built, pageIds }));
  const issueFor = (field: string) => issues.filter((i) => i.field === field);

  // The PC owns the key table: ask it whether the combo is usable.
  let keyCheck = $state<KeyCheck>({ valid: true, invalid: [] });
  /** The combo `keyCheck` answers for. */
  let checked = $state("");
  let keyRun = 0;
  $effect(() => {
    if (kind !== "keys") return;
    const names = [...combo];
    const run = ++keyRun;
    validateKeys(names)
      .then((result) => {
        if (run !== keyRun) return;
        keyCheck = result;
        checked = names.join("+");
      })
      .catch(() => {
        if (run === keyRun) keyCheck = { valid: false, invalid: [] };
      });
  });

  const comboOk = $derived(kind !== "keys" || (keyCheck.valid && checked === combo.join("+")));
  const canApply = $derived(issues.length === 0 && comboOk);
  /** Name, icon and color can be stored on their own. */
  const LOOK: readonly Field[] = ["label", "icon", "color"];
  const missing = $derived([
    ...new Set<Field>([
      ...issues.map((i) => i.field),
      ...(kind === "keys" && !keyCheck.valid ? (["combo"] as const) : []),
    ]),
  ]);

  function fields(): Fields {
    return $state.snapshot({
      label,
      icon,
      color,
      image,
      kind,
      target,
      args,
      cwd,
      combo,
      media,
      mic,
      level,
      devices,
      folderPages,
      pageId,
      text,
      command,
      steps,
      confirm,
    });
  }

  const actionText = () => JSON.stringify(buildAction());
  const blank = untrack(() => JSON.stringify(fields()));
  /** The action as stored; a resumed draft differs from whatever is stored. */
  let stored = $state(untrack(() => (kept ? "" : actionText())));
  /** What the button does has changes that are not stored yet. */
  const pending = $derived(!(live && kind === "folder") && actionText() !== stored);

  /** Set once nothing of this form must be stored any more (cancelled, deleted, added). */
  let discarded = false;

  /** The name, icon, color, picture and confirmation of an existing button follow the form. */
  $effect(() => {
    const look = { label, icon, color, image, confirm };
    untrack(() => {
      if (isNew || discarded || button?.id !== initial.id) return;
      if (issues.some((i) => LOOK.includes(i.field))) return;
      const next = tidyButton({ ...$state.snapshot(button), ...look });
      if (JSON.stringify(next) !== JSON.stringify(tidyButton($state.snapshot(button)))) {
        emitKey(next, false);
      }
    });
  });

  /** What to do with the form as it is now: store it, keep it as unfinished, or nothing. Read
   * now, run now or once the component is gone. */
  function leave(): () => void {
    if (discarded) return () => {};
    // The props cannot be read any more once the component is gone.
    const adding = isNew;
    const unsaved = local;
    const values = fields();
    const untouched = adding ? JSON.stringify(values) === blank : !pending && missing.length === 0;
    if (untouched) return () => env.store.forget(initial.id);
    if (canApply) {
      const next = tidyButton($state.snapshot(built));
      const action = actionText();
      return () => {
        if (discarded) return;
        if (adding) discarded = true;
        stored = action;
        env.store.forget(initial.id);
        emitKey(next, false);
      };
    }
    const record = {
      pageId: at.pageId,
      cell: adding ? { x: at.x, y: at.y } : undefined,
      label: values.label,
      fields: values,
      missing: [...missing],
    };
    return () => {
      if (!unsaved) env.store.keep(initial.id, record);
    };
  }

  onMount(() => env.store.onCommit(() => leave()()));
  onDestroy(() => {
    const adding = isNew;
    const finish = leave();
    queueMicrotask(() => {
      // After an undo or an import the form is stale.
      if (adding || env.store.revision === revision) finish();
    });
  });

  async function browse(folder: boolean, set: (path: string) => void) {
    try {
      const path = await pickPath(folder);
      if (path) set(path);
    } catch {
      // The dialog failing is not worth interrupting the form for.
    }
  }

  function done() {
    if (!canApply) return;
    // Applying another action drops the folder; choosing it again should offer what it held.
    if (live) folderPages = $state.snapshot(live);
    const next = tidyButton($state.snapshot(built));
    stored = actionText();
    if (isNew) discarded = true;
    env.store.forget(initial.id);
    emitKey(next, true);
    if (!isNew) onclose();
  }

  function discard(then: () => void) {
    discarded = true;
    env.store.forget(initial.id);
    then();
  }

  let form = $state<HTMLFormElement>();

  /** Moving on to something else applies what is complete. */
  function focusLeft(event: FocusEvent) {
    const to = event.relatedTarget;
    // Removing the form also fires this, with nowhere to go to: its state is not to be read then.
    if (!(to instanceof Node) || form?.contains(to)) return;
    if (isNew || !pending || !canApply) return;
    leave()();
  }
</script>

<form
  class="form"
  bind:this={form}
  onfocusout={focusLeft}
  onsubmit={(e) => {
    // The forms of a folder's buttons are inside this one: their submit is not ours.
    if (e.target !== e.currentTarget) return;
    e.preventDefault();
    done();
  }}
>
  <h3>{isNew ? t("button.new") : t("button.edit")}</h3>

  <label>
    {t("button.label")}
    <input bind:value={label} maxlength={LIMITS.name * 2} />
  </label>
  {#each issueFor("label") as issue (issue.message)}<p class="error">{t(issue.message)}</p>{/each}

  <div class="row pair">
    <label class="grow">
      {t("button.icon")}
      <input bind:value={icon} placeholder={t("button.iconHint")} />
    </label>
    <label class="grow">
      {t("button.color")}
      <span class="color-row">
        <input
          type="color"
          value={validColor(color) && color.length === 7 ? color : "#808080"}
          oninput={(e) => (color = e.currentTarget.value)}
          aria-label={t("button.color")}
        />
        <input bind:value={color} placeholder="#rrggbb" />
        <button type="button" onclick={() => (color = "")} disabled={color === ""}>×</button>
      </span>
    </label>
  </div>
  {#each [...issueFor("icon"), ...issueFor("color")] as issue (issue.message)}
    <p class="error">{t(issue.message)}</p>
  {/each}

  <ImagePicker
    bind:this={picker}
    bind:image
    {icon}
    {color}
    target={kind === "launch" ? target.trim() : ""}
  />

  <label>
    {t("button.action")}
    <select bind:value={kind} onchange={ensureFolderPage}>
      <option value="none">{t("action.kind.none")}</option>
      {#each ACTION_KINDS as k (k)}
        <option value={k} disabled={k === "folder" && depth >= LIMITS.maxFolderDepth}>
          {t(kindKey(k))}
        </option>
      {/each}
    </select>
  </label>

  {#if kind === "launch"}
    <label>
      {t("action.launch.target")}
      <span class="row">
        <input class="grow" bind:value={target} placeholder="notepad.exe, C:\\..., https://..." />
        <button
          type="button"
          onclick={() =>
            browse(false, (p) => {
              target = p;
              picker?.suggest(p);
            })}
        >
          {t("action.browse")}
        </button>
      </span>
    </label>
    <label>
      {t("action.launch.args")}
      <textarea bind:value={args} rows="3" placeholder={t("action.launch.argsHint")}></textarea>
    </label>
    <label>
      {t("action.launch.cwd")}
      <span class="row">
        <input class="grow" bind:value={cwd} />
        <button type="button" onclick={() => browse(true, (p) => (cwd = p))}>
          {t("action.browse")}
        </button>
      </span>
    </label>
    {#each [...issueFor("target"), ...issueFor("args"), ...issueFor("cwd")] as issue (issue.message)}
      <p class="error">{t(issue.message)}</p>
    {/each}
  {:else if kind === "keys"}
    <ComboBuilder bind:combo {keyNames} invalid={keyCheck.invalid} />
    {#each issueFor("combo") as issue (issue.message)}<p class="error">{t(issue.message)}</p>{/each}
    {#if !keyCheck.valid && keyCheck.invalid.length > 0}
      <p class="error">{t("error.combo.unknown", { keys: keyCheck.invalid.join(", ") })}</p>
    {/if}
  {:else if kind === "media"}
    <label>
      {t("action.media.key")}
      <select bind:value={media}>
        {#each MEDIA_KEYS as key (key)}<option value={key}>{t(mediaKey(key))}</option>{/each}
      </select>
    </label>
  {:else if kind === "micMute"}
    <label>
      {t("action.mic.mode")}
      <select bind:value={mic}>
        {#each MIC_MODES as mode (mode)}<option value={mode}>{t(micKey(mode))}</option>{/each}
      </select>
    </label>
  {:else if kind === "volume"}
    <label>
      {t("action.volume.level", { level })}
      <input type="range" min="0" max={LIMITS.maxLevel} bind:value={level} />
    </label>
    <p class="muted small">{t("action.volume.hint")}</p>
    {#each issueFor("level") as issue (issue.message)}<p class="error">{t(issue.message)}</p>{/each}
  {:else if kind === "audioOutput"}
    <AudioDevices bind:devices />
    {#each issueFor("devices") as issue (issue.message)}<p class="error">
        {t(issue.message)}
      </p>{/each}
  {:else if kind === "text"}
    <label>
      {t("action.text.label")}
      <textarea bind:value={text} rows="5"></textarea>
    </label>
    <p class="muted small">
      {t("action.text.count", { count: charCount(text), max: LIMITS.text })}
    </p>
    <p class="muted small">{t("action.text.hint")}</p>
    {#each issueFor("text") as issue (issue.message)}<p class="error">{t(issue.message)}</p>{/each}
  {:else if kind === "system"}
    <label>
      {t("action.system.command")}
      <select bind:value={command}>
        {#each SYSTEM_COMMANDS as c (c)}<option value={c}>{t(commandKey(c))}</option>{/each}
      </select>
    </label>
    <p class="muted small">{t("action.system.hint")}</p>
  {:else if kind === "macro"}
    <MacroEditor bind:steps {keyNames} {issues} />
  {:else if kind === "openPage"}
    <label>
      {t("action.openPage.page")}
      <select bind:value={pageId}>
        {#each linkTargets as target (target.id)}<option value={target.id}>
            {target.label}
          </option>{/each}
      </select>
    </label>
    {#each issueFor("pageId") as issue (issue.message)}<p class="error">
        {t(issue.message)}
      </p>{/each}
  {:else if kind === "folder"}
    <div class="nested">
      <p class="muted">{t("action.folder.hint")}</p>
      <PagesEditor
        bind:pages={() => insidePages, setInsidePages}
        local={local || !live}
        depth={depth + 1}
        {linkTargets}
        {keyNames}
      />
    </div>
    {#each issueFor("folder") as issue (issue.message)}<p class="error">
        {t(issue.message)}
      </p>{/each}
  {/if}

  {#if canConfirm(built.action)}
    {@const forced = alwaysConfirms(built.action)}
    <label class="check">
      <input
        type="checkbox"
        checked={forced || confirm}
        disabled={forced}
        onchange={(e) => (confirm = e.currentTarget.checked)}
      />
      {t("button.confirm")}
    </label>
    {#if forced}<p class="muted small">{t("button.confirmForced")}</p>{/if}
  {/if}

  <div aria-live="polite">
    {#if missing.length > 0 && (isNew || kind !== "none" || pending)}
      <p class="unfinished">
        {t("button.unfinished", {
          what: missing.map((field) => t(`unfinished.${field}`)).join(", "),
        })}
      </p>
    {:else if pending && !isNew}
      <p class="muted small">{t("button.pending")}</p>
    {/if}
  </div>

  <div class="row actions">
    <button type="submit" class="primary" disabled={!canApply}>{t("button.apply")}</button>
    {#if isNew || pending}
      <button type="button" onclick={() => discard(onclose)}>{t("button.cancel")}</button>
    {/if}
    {#if !isNew}
      <button type="button" onclick={onduplicate}>{t("button.duplicate")}</button>
      <button type="button" class="danger" onclick={() => discard(onremove)}>
        {t("button.delete")}
      </button>
    {/if}
  </div>
</form>

<style>
  .form {
    display: grid;
    /* Without this the implicit column grows to the widest control. */
    grid-template-columns: minmax(0, 1fr);
    gap: 0.6rem;
    padding: 1rem;
    background: var(--color-surface);
    border: 1px solid var(--color-border);
    border-radius: 8px;
  }
  h3 {
    margin: 0;
    color: var(--color-accent);
  }
  label {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.25rem;
    color: var(--color-muted);
    font-size: 0.85rem;
  }
  label :global(input),
  label :global(select),
  label :global(textarea) {
    color: var(--color-text);
  }
  .row {
    display: flex;
    gap: 0.5rem;
    align-items: end;
  }
  .color-row {
    display: flex;
    gap: 0.4rem;
  }
  .color-row input:not([type="color"]) {
    flex: 1;
    width: 0;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  /* Icon and color share a line only when both fit. */
  .pair {
    flex-wrap: wrap;
  }
  .pair .grow {
    flex-basis: 10rem;
  }
  .nested {
    border-left: 2px solid var(--color-border);
    padding-left: 0.8rem;
  }
  .unfinished {
    margin: 0;
    color: var(--color-warn);
    font-size: 0.85rem;
  }
  .actions {
    flex-wrap: wrap;
    align-items: center;
  }
  .error {
    margin: 0;
    color: var(--color-danger);
    font-size: 0.85rem;
  }
  .muted {
    color: var(--color-muted);
  }
  .small {
    margin: 0;
    font-size: 0.8rem;
  }
  label.check {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    color: var(--color-text);
  }
</style>
