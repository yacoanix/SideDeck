/** Pure helpers of the editor: ids, defaults, reordering and form validation. */

import type {
  Action,
  ActionKind,
  AutoShow,
  Button,
  Config,
  MediaKey,
  MicMode,
  Page,
} from "../api/config";
import type { MessageKey } from "../i18n";
import { MAX_COMBO } from "./combo";

/** Mirrors the limits of the Rust sanitizer (`config.rs`, `actions/launch.rs`). */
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
} as const;

export const ACTION_KINDS: readonly ActionKind[] = [
  "launch",
  "keys",
  "media",
  "micMute",
  "folder",
  "openPage",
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
  "label" | "icon" | "color" | "target" | "args" | "cwd" | "combo" | "pageId" | "folder";

export interface Issue {
  field: Field;
  message: MessageKey;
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
      if (action.combo.length === 0 || action.combo.length > MAX_COMBO) {
        issues.push({ field: "combo", message: "error.combo.size" });
      }
      break;
    case "openPage":
      if (!pageIds.has(action.pageId)) {
        issues.push({ field: "pageId", message: "error.page.missing" });
      }
      break;
    case "folder":
      if (action.pages.length === 0) {
        issues.push({ field: "folder", message: "error.folder.empty" });
      }
      break;
    case "media":
    case "micMute":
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
    case "folder":
      return { kind, pages: [newPage("1")] };
    case "openPage":
      return { kind, pageId: pageIds[0] ?? "" };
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
