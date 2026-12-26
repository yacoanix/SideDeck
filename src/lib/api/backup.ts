/** Backup commands. The file dialogs open on the PC side; no path ever comes from here. */

import { invoke } from "@tauri-apps/api/core";
import type { Action, Config } from "./config";

/** An action that does something on the PC (folders and page links only move around). */
export type ImportAction = Exclude<Action, { kind: "folder" | "openPage" }>;

export interface ImportEntry {
  /** Label of the button. */
  label: string;
  /** Its texts have hidden characters spelt out: for display only. */
  action: ImportAction;
}

export interface ImportPreview {
  /** One-time id to confirm this import. */
  id: string;
  pages: number;
  buttons: number;
  images: number;
  actions: ImportEntry[];
}

export type RefusalReason = "tooLarge" | "notBackup" | "newer" | "invalid" | "badImage";

export type ImportChoice =
  | { status: "cancelled" }
  | { status: "ready"; preview: ImportPreview }
  | { status: "refused"; reason: RefusalReason; detail: string | null };

/** Asks where to save and writes the backup; `false` when cancelled. */
export function exportBackup(): Promise<boolean> {
  return invoke<boolean>("export_backup");
}

/** Asks for a file and returns what it holds; nothing is applied. */
export function chooseBackup(): Promise<ImportChoice> {
  return invoke<ImportChoice>("choose_backup");
}

export function cancelImport(): Promise<void> {
  return invoke<void>("cancel_import");
}

/** Applies exactly the previewed content. */
export function applyImport(id: string): Promise<Config> {
  return invoke<Config>("apply_import", { id });
}

export function canUndoImport(): Promise<boolean> {
  return invoke<boolean>("can_undo_import");
}

export function undoImport(): Promise<Config> {
  return invoke<Config>("undo_import");
}
