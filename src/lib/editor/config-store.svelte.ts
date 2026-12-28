// The one owner of the config while the window is open. There is no Save button: every change is
// stored by itself.
//
// Every write goes through one queue, so that a slow one never overwrites a newer one, and each
// write is built when its turn comes from what is stored and what is wanted then.
//
// - Settings: a change sends the stored config with only its own fields replaced. Until the PC
//   answers, `view` shows the requested value; when the PC refuses, it falls back to the stored one.
// - Pages: `pages` is what the Layout tab edits. The answer of a save never replaces it. When a
//   save fails the edits stay, to be retried.
import {
  type Button,
  type Config,
  type Page,
  saveConfig,
  type SensorsConfig,
  setLan,
} from "#lib/api/config.ts";
import { errorMessage } from "#lib/api/status.ts";
import { History } from "#lib/editor/history.ts";
import type { Rect } from "#lib/editor/layout.ts";
import { type Field, validPort } from "#lib/editor/model.ts";
import { applyButton, placeNewButton, publishable } from "#lib/editor/pages.ts";
import { t } from "#lib/i18n/index.ts";

export type SettingsPatch = Partial<
  Pick<
    Config,
    | "theme"
    | "animation"
    | "panelBrightness"
    | "autoPages"
    | "adbAutoReverse"
    | "adbAutoOpen"
    | "checkUpdates"
    | "lanEnabled"
    | "discovery"
  >
> & { sensors?: Partial<SensorsConfig> };

/** What to say next to a control after a change. */
export interface Note {
  error: string | null;
}

export type SaveState =
  { kind: "idle" } | { kind: "saving" } | { kind: "saved" } | { kind: "error"; message: string };

/** A button whose form is not complete: it waits here and never reaches the config. */
export interface Unfinished<Fields = unknown> {
  pageId: string;
  /** Where a button that does not exist yet goes; absent for an existing one. */
  cell?: Pick<Rect, "x" | "y">;
  label: string;
  /** What the form holds, to go on with it. */
  fields: Fields;
  missing: Field[];
}

/** How long "Saved" stays on screen. */
export const NOTE_MS = 2500;
/** How long typing must stop before the pages are saved. */
export const TYPING_MS = 800;
/** How long "Deleted · Undo" stays on screen. */
export const TOAST_MS = 6000;

interface Change {
  /** Names the control: a newer change of it replaces one that is not being sent yet. */
  id: string;
  patch: SettingsPatch;
  /** Set while the change waits for the user to stop (slider, port field). */
  timer?: ReturnType<typeof setTimeout>;
}

function apply(config: Config, patch: SettingsPatch): Config {
  const { sensors, ...rest } = patch;
  return { ...config, ...rest, sensors: { ...config.sensors, ...sensors } };
}

export class ConfigStore {
  /** The config as the PC last stored it. */
  saved = $state.raw<Config | null>(null);
  notes = $state<Record<string, Note | undefined>>({});
  /** The pages being edited. */
  pages = $state<Page[]>([]);
  status = $state.raw<SaveState>({ kind: "idle" });
  /** Grows when the pages are replaced (undo, import): open forms are stale then. */
  revision = $state(0);
  unfinished = $state<Record<string, Unfinished | undefined>>({});
  canUndo = $state(false);
  canRedo = $state(false);
  /** Something was just deleted: offer to undo it. */
  showDeleted = $state(false);

  /** Changes of settings asked for and not yet answered, oldest first. */
  #changes = $state.raw<Change[]>([]);
  #queue: Promise<unknown> = Promise.resolve();
  // Bookkeeping nothing renders.
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  #fading = new Map<string, ReturnType<typeof setTimeout>>();
  #history = new History();
  /** The pages last stored, as text: what does not differ from it is not saved again. */
  #sent = $state("[]");
  #pagesTimer: ReturnType<typeof setTimeout> | undefined;
  #pagesQueued = false;
  #statusTimer: ReturnType<typeof setTimeout> | undefined;
  #toastTimer: ReturnType<typeof setTimeout> | undefined;
  #deleting = false;
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  #committers = new Set<() => void>();

  /** The stored config with the changes in flight on top: what the controls show. */
  get view(): Config | null {
    const saved = this.saved;
    return saved && this.#changes.reduce((config, c) => apply(config, c.patch), saved);
  }

  /** The pages have something that is not stored yet. */
  get dirty(): boolean {
    return this.saved !== null && this.#wanted() !== this.#sent;
  }

  /** Takes the config the PC holds (on opening, or after it was replaced by an import). */
  load(config: Config): void {
    clearTimeout(this.#pagesTimer);
    this.#pagesTimer = undefined;
    this.saved = config;
    this.pages = structuredClone(config.pages);
    this.#sent = JSON.stringify(config.pages);
    this.#history.reset(JSON.stringify(config.pages));
    this.unfinished = {};
    this.status = { kind: "idle" };
    this.showDeleted = false;
    this.revision += 1;
    this.#syncHistory();
  }

  /** Runs `task` after every write asked for before it, and before every later one. */
  exclusive<T>(task: () => Promise<T>): Promise<T> {
    const result = this.#queue.then(task);
    this.#queue = result.catch(() => undefined);
    return result;
  }

  // ---- settings ------------------------------------------------------------------------------

  /** Applies a setting, at once or after `delay` without newer changes of the same control. */
  change(id: string, patch: SettingsPatch, delay = 0): void {
    this.cancel(id);
    const port = patch.sensors?.lhmPort;
    if (port !== undefined && !validPort(port)) {
      this.report(id, t("error.port.invalid"));
      return;
    }
    this.#clearNote(id);
    const change: Change = { id, patch };
    this.#changes = [...this.#changes, change];
    if (delay > 0) change.timer = setTimeout(() => this.#send(change), delay);
    else this.#send(change);
  }

  /** Drops a change that is still waiting. */
  cancel(id: string): void {
    for (const c of this.#changes) if (c.id === id && c.timer) clearTimeout(c.timer);
    this.#changes = this.#changes.filter((c) => !(c.id === id && c.timer));
  }

  /** Shows "Saved" (`null`) or a failure next to a control. */
  report(id: string, error: string | null): void {
    this.#clearNote(id);
    this.notes[id] = { error };
    if (error === null) {
      this.#fading.set(
        id,
        setTimeout(() => this.#clearNote(id), NOTE_MS),
      );
    }
  }

  #clearNote(id: string) {
    clearTimeout(this.#fading.get(id));
    delete this.notes[id];
  }

  #send(change: Change) {
    change.timer = undefined;
    void this.exclusive(async () => {
      try {
        if (!this.saved) return;
        const next = apply(this.saved, change.patch);
        const { lanEnabled, discovery } = change.patch;
        // The Wi-Fi switches have their own command: a save keeps the stored ones.
        this.saved =
          lanEnabled === undefined && discovery === undefined
            ? await saveConfig(next)
            : await setLan(next.lanEnabled, next.discovery);
        this.report(change.id, null);
      } catch (e) {
        this.report(change.id, errorMessage(e));
      } finally {
        this.#changes = this.#changes.filter((c) => c !== change);
      }
    });
  }

  // ---- pages ---------------------------------------------------------------------------------

  /** Call after any change of `pages`. `typing` is the field being typed in, if any: the save
   * then waits for a pause, and the keystrokes make one undo step. */
  pagesChanged(typing: unknown = null): void {
    if (!this.saved) return;
    if (this.#history.record(JSON.stringify(this.pages), typing)) {
      this.#syncHistory();
      this.#toast(this.#deleting);
      this.#deleting = false;
    } else if (this.#pagesTimer !== undefined) {
      // Nothing new: the save that waits for the typing to stop keeps waiting.
      return;
    }
    clearTimeout(this.#pagesTimer);
    this.#pagesTimer = undefined;
    if (this.#wanted() === this.#sent) return;
    if (typing === null) this.#queuePages();
    else this.#pagesTimer = setTimeout(() => this.#queuePages(), TYPING_MS);
  }

  /** The focus left a field: what was typed is one finished step, and is saved now. */
  seal(): void {
    this.#history.seal();
    if (this.#pagesTimer !== undefined) {
      clearTimeout(this.#pagesTimer);
      this.#queuePages();
    }
  }

  /** The next change removes something. */
  deleting(): void {
    this.#deleting = true;
  }

  retry(): void {
    this.#queuePages();
  }

  undo(): void {
    this.#travel(this.#history.undo());
  }

  redo(): void {
    this.#travel(this.#history.redo());
  }

  #travel(state: string | null) {
    if (state === null) return;
    this.pages = JSON.parse(state) as Page[];
    this.revision += 1;
    this.#toast(false);
    this.#syncHistory();
    clearTimeout(this.#pagesTimer);
    this.#queuePages();
  }

  #syncHistory() {
    this.canUndo = this.#history.canUndo;
    this.canRedo = this.#history.canRedo;
  }

  #toast(on: boolean) {
    clearTimeout(this.#toastTimer);
    this.showDeleted = on;
    if (on) this.#toastTimer = setTimeout(() => (this.showDeleted = false), TOAST_MS);
  }

  #wanted(): string {
    return JSON.stringify(publishable($state.snapshot(this.pages)));
  }

  #setStatus(status: SaveState) {
    clearTimeout(this.#statusTimer);
    this.status = status;
    if (status.kind === "saved") {
      this.#statusTimer = setTimeout(() => (this.status = { kind: "idle" }), NOTE_MS);
    }
  }

  /** At most one save waits in the queue: it takes the pages as they are when its turn comes. */
  #queuePages() {
    this.#pagesTimer = undefined;
    if (this.#pagesQueued) return;
    this.#pagesQueued = true;
    void this.exclusive(async () => {
      this.#pagesQueued = false;
      if (!this.saved) return;
      const wanted = this.#wanted();
      if (wanted === this.#sent) {
        if (this.status.kind === "error") this.#setStatus({ kind: "idle" });
        return;
      }
      this.#setStatus({ kind: "saving" });
      try {
        this.saved = await saveConfig({ ...this.saved, pages: JSON.parse(wanted) as Page[] });
        this.#sent = wanted;
        this.#setStatus({ kind: "saved" });
      } catch (e) {
        this.#setStatus({ kind: "error", message: errorMessage(e) });
      }
    });
  }

  // ---- forms and flushing --------------------------------------------------------------------

  /** Replaces an existing button wherever it is; `false` when it is not in these pages. */
  applyButton(button: Button): boolean {
    return applyButton(this.pages, button);
  }

  placeButton(pageId: string, button: Button, cell: Pick<Rect, "x" | "y">): boolean {
    return placeNewButton(this.pages, pageId, button, cell);
  }

  keep(id: string, record: Unfinished): void {
    this.unfinished[id] = record;
  }

  forget(id: string): void {
    delete this.unfinished[id];
  }

  /** `commit` applies what an open form holds back. Returns the function that unregisters it. */
  onCommit(commit: () => void): () => void {
    this.#committers.add(commit);
    return () => void this.#committers.delete(commit);
  }

  /** Sends everything that is waiting and resolves when the PC has answered. With `forms`, open
   * forms apply what they can first (the window is closing, or the PC is about to restart). */
  async flush(forms = false): Promise<void> {
    if (forms) {
      for (const commit of this.#committers) commit();
      this.pagesChanged();
    }
    for (const c of this.#changes) {
      if (c.timer) {
        clearTimeout(c.timer);
        this.#send(c);
      }
    }
    if (this.#pagesTimer !== undefined) {
      clearTimeout(this.#pagesTimer);
      this.#queuePages();
    }
    await this.#queue;
  }
}
