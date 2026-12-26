/** Pure helpers of the editor: ids, defaults, reordering and form validation. */

import type {
  Action,
  ActionKind,
  AudioDevice,
  AutoShow,
  Button,
  Config,
  MacroStep,
  MediaKey,
  MicMode,
  Page,
  StepKind,
  SystemCommand,
} from "../api/config";
import type { MessageKey } from "../i18n";
import { MAX_COMBO } from "./combo";

/** Mirrors the limits of the Rust sanitizer (`config.rs` and `actions/`). */
export const LIMITS = {
  name: 64,
  icon: 16,
  target: 1024,
  args: 32,
  arg: 1024,
  maxGrid: 12,
  maxPages: 32,
  maxFolderDepth: 3,
  programs: 10,
  programName: 128,
  text: 1000,
  macroSteps: 20,
  minDelay: 10,
  maxDelay: 10_000,
  totalDelay: 30_000,
  maxLevel: 100,
  audioDevices: 8,
  deviceId: 256,
  deviceName: 128,
} as const;

export const ACTION_KINDS: readonly ActionKind[] = [
  "launch",
  "keys",
  "media",
  "micMute",
  "volume",
  "audioOutput",
  "folder",
  "openPage",
  "text",
  "system",
  "macro",
];

export const SYSTEM_COMMANDS: readonly SystemCommand[] = [
  "lock",
  "sleep",
  "displayOff",
  "restart",
  "shutdown",
];

export const STEP_KINDS: readonly StepKind[] = [
  "keys",
  "text",
  "media",
  "micMute",
  "volume",
  "audioOutput",
  "launch",
  "delay",
];

export const MEDIA_KEYS: readonly MediaKey[] = [
  "playPause",
  "next",
  "previous",
  "stop",
  "volumeUp",
  "volumeDown",
  "mute",
];

export const MIC_MODES: readonly MicMode[] = ["toggle", "mute", "unmute"];

/** A random id such as `b-1f3a9c2e` (ids are unique across the whole config). */
export function newId(prefix: string): string {
  const bytes = new Uint8Array(4);
  crypto.getRandomValues(bytes);
  return `${prefix}-${Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("")}`;
}

export function newPage(name: string): Page {
  return { id: newId("p"), name, columns: 4, rows: 3, buttons: [], indicators: [] };
}

export function newButton(): Button {
  return { id: newId("b"), label: "", icon: null, color: null, action: null };
}

/** Moves an item and returns a new array (the same array when nothing changes). */
export function moveItem<T>(list: readonly T[], from: number, to: number): T[] {
  const copy = [...list];
  if (from === to || from < 0 || to < 0 || from >= copy.length || to >= copy.length) return copy;
  const [item] = copy.splice(from, 1);
  copy.splice(to, 0, item);
  return copy;
}

export function validColor(color: string): boolean {
  return /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/.test(color);
}

/** Length in code points, like Rust's `chars().count()`. */
export function charCount(text: string): number {
  return Array.from(text).length;
}

/** One argument per line, empty lines dropped. */
export function parseArgs(text: string): string[] {
  return text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
}

export function joinArgs(args: readonly string[]): string {
  return args.join("\n");
}

function scheme(target: string): string | null {
  const i = target.indexOf(":");
  if (i < 0) return null;
  const s = target.slice(0, i);
  return s.length > 1 && /^[A-Za-z][A-Za-z0-9+.-]*$/.test(s) ? s : null;
}

const hasControl = (text: string) => /[\0\r\n]/.test(text);

export type Field =
  | "label"
  | "icon"
  | "color"
  | "target"
  | "args"
  | "cwd"
  | "combo"
  | "pageId"
  | "folder"
  | "text"
  | "steps"
  | "level"
  | "devices";

export interface Issue {
  field: Field;
  message: MessageKey;
  /** Index of the macro step the issue belongs to. */
  step?: number;
}

/** A text the PC accepts: 1 to 1000 characters, no controls other than newline and tab. */
export function textIssues(text: string): Issue[] {
  if (text === "") return [{ field: "text", message: "error.text.empty" }];
  if (charCount(text) > LIMITS.text) return [{ field: "text", message: "error.text.long" }];
  if (/\p{Cc}/u.test(text.replace(/[\n\t]/g, ""))) {
    return [{ field: "text", message: "error.text.control" }];
  }
  return [];
}

export function volumeIssues(level: number): Issue[] {
  return Number.isInteger(level) && level >= 0 && level <= LIMITS.maxLevel
    ? []
    : [{ field: "level", message: "error.volume.level" }];
}

/** One to eight distinct devices, as the PC accepts them. */
export function deviceIssues(devices: readonly AudioDevice[]): Issue[] {
  if (devices.length === 0) return [{ field: "devices", message: "error.audio.empty" }];
  if (devices.length > LIMITS.audioDevices) {
    return [{ field: "devices", message: "error.audio.size" }];
  }
  const fits = (text: string, max: number) =>
    text !== "" && charCount(text) <= max && !/\p{Cc}/u.test(text);
  const ok =
    devices.every((d) => fits(d.id, LIMITS.deviceId) && fits(d.name, LIMITS.deviceName)) &&
    new Set(devices.map((d) => d.id)).size === devices.length;
  return ok ? [] : [{ field: "devices", message: "error.audio.invalid" }];
}

/** A line of the output device list. */
export interface DeviceRow {
  device: AudioDevice;
  /** Place in the button's list, from 1; 0 when not chosen. */
  order: number;
  /** A saved device that the PC does not have right now. */
  offline: boolean;
}

/** The connected devices followed by the chosen ones that are missing. `connected` is `null`
 * while unknown: nothing is then reported as missing. */
export function deviceRows(
  connected: readonly AudioDevice[] | null,
  chosen: readonly AudioDevice[],
): DeviceRow[] {
  const order = (id: string) => chosen.findIndex((d) => d.id === id) + 1;
  const present = new Set(connected?.map((d) => d.id));
  return [
    ...(connected ?? []).map((device) => ({ device, order: order(device.id), offline: false })),
    ...chosen
      .filter((d) => !present.has(d.id))
      .map((device) => ({ device, order: order(device.id), offline: connected !== null })),
  ];
}

/** Adds the device at the end of the list, or takes it out. */
export function toggleDevice(
  chosen: readonly AudioDevice[],
  device: AudioDevice,
  on: boolean,
): AudioDevice[] {
  const rest = chosen.filter((d) => d.id !== device.id);
  return on ? [...rest, { id: device.id, name: device.name }] : rest;
}

/** A macro step as the form holds it: every field of every kind, so switching kinds keeps them. */
export interface StepDraft {
  /** Identifies the step in the list while it moves. */
  key: string;
  kind: StepKind;
  combo: string[];
  text: string;
  media: MediaKey;
  mic: MicMode;
  level: number;
  devices: AudioDevice[];
  target: string;
  /** One argument per line. */
  args: string;
  cwd: string;
  /** `null` while the number field is empty. */
  ms: number | null;
}

export function newStepDraft(kind: StepKind): StepDraft {
  return {
    key: newId("s"),
    kind,
    combo: [],
    text: "",
    media: "playPause",
    mic: "toggle",
    level: 50,
    devices: [],
    target: "",
    args: "",
    cwd: "",
    ms: 500,
  };
}

export function toStepDraft(step: MacroStep): StepDraft {
  const draft = newStepDraft(step.kind);
  switch (step.kind) {
    case "keys":
      draft.combo = [...step.combo];
      break;
    case "text":
      draft.text = step.text;
      break;
    case "media":
      draft.media = step.key;
      break;
    case "micMute":
      draft.mic = step.mode;
      break;
    case "volume":
      draft.level = step.level;
      break;
    case "audioOutput":
      draft.devices = step.devices.map((d) => ({ ...d }));
      break;
    case "launch":
      draft.target = step.target;
      draft.args = joinArgs(step.args);
      draft.cwd = step.cwd ?? "";
      break;
    case "delay":
      draft.ms = step.ms;
      break;
  }
  return draft;
}

export function toStep(draft: StepDraft): MacroStep {
  switch (draft.kind) {
    case "keys":
      return { kind: "keys", combo: [...draft.combo] };
    case "text":
      return { kind: "text", text: draft.text };
    case "media":
      return { kind: "media", key: draft.media };
    case "micMute":
      return { kind: "micMute", mode: draft.mic };
    case "volume":
      return { kind: "volume", level: draft.level };
    case "audioOutput":
      return { kind: "audioOutput", devices: draft.devices.map((d) => ({ ...d })) };
    case "launch":
      return {
        kind: "launch",
        target: draft.target.trim(),
        args: parseArgs(draft.args),
        cwd: draft.cwd.trim() === "" ? null : draft.cwd.trim(),
      };
    case "delay":
      return { kind: "delay", ms: draft.ms ?? 0 };
  }
}

function comboIssues(combo: readonly string[]): Issue[] {
  return combo.length === 0 || combo.length > MAX_COMBO
    ? [{ field: "combo", message: "error.combo.size" }]
    : [];
}

function stepIssues(step: MacroStep): Issue[] {
  switch (step.kind) {
    case "keys":
      return comboIssues(step.combo);
    case "text":
      return textIssues(step.text);
    case "launch":
      return launchIssues(step.target, step.args, step.cwd ?? "");
    case "delay": {
      const ok =
        Number.isInteger(step.ms) && step.ms >= LIMITS.minDelay && step.ms <= LIMITS.maxDelay;
      return ok ? [] : [{ field: "steps", message: "error.macro.delay" }];
    }
    case "volume":
      return volumeIssues(step.level);
    case "audioOutput":
      return deviceIssues(step.devices);
    case "media":
    case "micMute":
      return [];
  }
}

export function macroIssues(steps: readonly MacroStep[]): Issue[] {
  if (steps.length === 0) return [{ field: "steps", message: "error.macro.empty" }];
  const issues: Issue[] = steps.flatMap((step, index) =>
    stepIssues(step).map((issue) => ({ ...issue, step: index })),
  );
  if (steps.length > LIMITS.macroSteps) {
    issues.push({ field: "steps", message: "error.macro.size" });
  }
  const waits = steps.reduce((sum, s) => (s.kind === "delay" ? sum + s.ms : sum), 0);
  if (waits > LIMITS.totalDelay) issues.push({ field: "steps", message: "error.macro.total" });
  return issues;
}

/** Restart and shutdown always ask for a second tap. */
export function alwaysConfirms(action: Action | null | undefined): boolean {
  return action?.kind === "system" && ["restart", "shutdown"].includes(action.command);
}

/** Whether pressing does something on the PC, so asking for confirmation makes sense. */
export function canConfirm(action: Action | null | undefined): boolean {
  return !!action && action.kind !== "folder" && action.kind !== "openPage";
}

/** Validates a launch target the way the PC does (path, program or plain http(s) URL). */
export function launchIssues(target: string, args: readonly string[], cwd: string): Issue[] {
  const issues: Issue[] = [];
  if (target.trim() === "") {
    issues.push({ field: "target", message: "error.target.empty" });
  } else if (target.length > LIMITS.target || hasControl(target)) {
    issues.push({ field: "target", message: "error.target.invalid" });
  } else {
    const s = scheme(target);
    if (s !== null) {
      const web = s.toLowerCase() === "http" || s.toLowerCase() === "https";
      const afterScheme = target.slice(s.length);
      const rest = afterScheme.startsWith("://") ? afterScheme.slice(3) : "";
      if (!web) {
        issues.push({ field: "target", message: "error.target.scheme" });
      } else if (rest === "" || /^[/?#]/.test(rest)) {
        issues.push({ field: "target", message: "error.target.url" });
      } else if (args.length > 0) {
        issues.push({ field: "args", message: "error.target.urlArgs" });
      }
    }
  }
  if (args.length > LIMITS.args || args.some((a) => a.length > LIMITS.arg || hasControl(a))) {
    issues.push({ field: "args", message: "error.args.invalid" });
  }
  if (cwd !== "" && (cwd.length > LIMITS.target || hasControl(cwd))) {
    issues.push({ field: "cwd", message: "error.cwd.invalid" });
  }
  return issues;
}

/** Everything a form needs to validate a button before applying it. */
export interface ButtonCheck {
  button: Button;
  /** Ids of every page the button may link to. */
  pageIds: ReadonlySet<string>;
}

export function buttonIssues({ button, pageIds }: ButtonCheck): Issue[] {
  const issues: Issue[] = [];
  if (charCount(button.label) > LIMITS.name) {
    issues.push({ field: "label", message: "error.label.long" });
  }
  if (button.icon && charCount(button.icon) > LIMITS.icon) {
    issues.push({ field: "icon", message: "error.icon.long" });
  }
  if (button.color && !validColor(button.color)) {
    issues.push({ field: "color", message: "error.color.invalid" });
  }
  const action = button.action;
  if (!action) return issues;
  switch (action.kind) {
    case "launch":
      issues.push(...launchIssues(action.target, action.args, action.cwd ?? ""));
      break;
    case "keys":
      issues.push(...comboIssues(action.combo));
      break;
    case "text":
      issues.push(...textIssues(action.text));
      break;
    case "macro":
      issues.push(...macroIssues(action.steps));
      break;
    case "openPage":
      if (!pageIds.has(action.pageId)) {
        issues.push({ field: "pageId", message: "error.page.missing" });
      }
      break;
    case "volume":
      issues.push(...volumeIssues(action.level));
      break;
    case "audioOutput":
      issues.push(...deviceIssues(action.devices));
      break;
    case "folder":
      if (action.pages.length === 0) {
        issues.push({ field: "folder", message: "error.folder.empty" });
      }
      break;
    case "media":
    case "micMute":
    case "system":
      break;
  }
  return issues;
}

/** The folder pages a button form edits in place in the config, or `null` while the folder only
 * exists in the form (a button not added yet, or not a folder until "Apply"). */
export function liveFolderPages(button: Button, isNew: boolean): Page[] | null {
  return !isNew && button.action?.kind === "folder" ? button.action.pages : null;
}

/** A page with the id path used to label it in the "open page" selector. */
export interface PageRef {
  id: string;
  label: string;
}

/** Every page of the tree (folder pages included), labelled with its folder path. */
export function collectPages(pages: readonly Page[], prefix = ""): PageRef[] {
  const out: PageRef[] = [];
  for (const page of pages) {
    const label = prefix ? `${prefix} / ${page.name}` : page.name;
    out.push({ id: page.id, label });
    for (const button of page.buttons) {
      if (button.action?.kind === "folder") {
        out.push(...collectPages(button.action.pages, `${label} / ${button.label || button.id}`));
      }
    }
  }
  return out;
}

/** The default (empty) action of a kind, used when the user switches kinds. */
export function defaultAction(kind: ActionKind, pageIds: readonly string[]): Action {
  switch (kind) {
    case "launch":
      return { kind, target: "", args: [], cwd: null };
    case "keys":
      return { kind, combo: [] };
    case "media":
      return { kind, key: "playPause" };
    case "micMute":
      return { kind, mode: "toggle" };
    case "volume":
      return { kind, level: 50 };
    case "audioOutput":
      return { kind, devices: [] };
    case "folder":
      return { kind, pages: [newPage("1")] };
    case "openPage":
      return { kind, pageId: pageIds[0] ?? "" };
    case "text":
      return { kind, text: "" };
    case "system":
      return { kind, command: "lock" };
    case "macro":
      return { kind, steps: [] };
  }
}

/** Whether a LibreHardwareMonitor port is usable (1-65535). */
export function validPort(port: number): boolean {
  return Number.isInteger(port) && port >= 1 && port <= 65535;
}

/** Drops empty optional fields so the saved config stays tidy. */
export function tidyButton(button: Button): Button {
  const out: Button = { id: button.id, label: button.label.trim() };
  const icon = button.icon?.trim();
  if (icon) out.icon = icon;
  if (button.image) out.image = button.image;
  const color = button.color?.trim();
  if (color) out.color = color;
  if (button.action) out.action = button.action;
  if (button.confirm && canConfirm(button.action)) out.confirm = true;
  const { x, y, w, h } = button;
  if (x != null && y != null && w != null && h != null) Object.assign(out, { x, y, w, h });
  return out;
}

/** Why `name` cannot be added to a page rule that already has `chosen`, or `null` when it can.
 * Mirrors the Rust sanitizer: a bare executable file name, never a path. */
export function programIssue(name: string, chosen: readonly string[]): MessageKey | null {
  const lower = name.toLowerCase();
  if (
    lower.length <= ".exe".length ||
    !lower.endsWith(".exe") ||
    name.trim() !== name ||
    charCount(name) > LIMITS.programName ||
    /[\\/:*?"<>|\p{Cc}]/u.test(name)
  ) {
    return "error.program.invalid";
  }
  if (chosen.some((p) => p.toLowerCase() === lower)) return "error.program.duplicate";
  return chosen.length >= LIMITS.programs ? "error.program.full" : null;
}

/** The rule to store, or `null` when it asks for nothing (the page then has none). */
export function autoShowRule(programs: readonly string[], games: boolean): AutoShow | null {
  if (programs.length === 0 && !games) return null;
  const rule: AutoShow = {};
  if (programs.length > 0) rule.programs = [...programs];
  if (games) rule.games = true;
  return rule;
}

/** The open programs that are not in the rule yet. */
export function notChosen(open: readonly string[], chosen: readonly string[]): string[] {
  const has = new Set(chosen.map((p) => p.toLowerCase()));
  return open.filter((name) => !has.has(name.toLowerCase()));
}

/** Ids of the pages that a button of `config` refers to via `openPage` and that no longer exist. */
export function danglingLinks(config: Config): string[] {
  const ids = new Set(collectPages(config.pages).map((p) => p.id));
  const bad: string[] = [];
  const walk = (pages: readonly Page[]) => {
    for (const page of pages) {
      for (const b of page.buttons) {
        if (b.action?.kind === "openPage" && !ids.has(b.action.pageId)) bad.push(b.id);
        if (b.action?.kind === "folder") walk(b.action.pages);
      }
    }
  };
  walk(config.pages);
  return bad;
}
