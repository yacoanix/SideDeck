import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** What the PC knows about updates. */
export interface UpdateStatus {
  /** This build can update itself. */
  supported: boolean;
  currentVersion: string;
  /** The newer version found by the last check. */
  version: string | null;
  /** The user chose "Later" for that version. */
  dismissed: boolean;
  /** A download or installer launch is running. */
  installing: boolean;
}

export type CheckOutcome = "unavailable" | "upToDate" | "available";

export type InstallOutcome = "restarting" | "declined" | "upToDate" | "unavailable";

/** Download progress in bytes. */
export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

export function updateStatus(): Promise<UpdateStatus> {
  return invoke<UpdateStatus>("update_status");
}

export function checkForUpdate(): Promise<CheckOutcome> {
  return invoke<CheckOutcome>("check_for_update");
}

export function dismissUpdate(): Promise<void> {
  return invoke("dismiss_update");
}

/** Downloads, verifies and installs the newest release; the app restarts on success. */
export function installUpdate(
  onProgress: (progress: UpdateProgress) => void,
): Promise<InstallOutcome> {
  const channel = new Channel<UpdateProgress>();
  channel.onmessage = onProgress;
  return invoke<InstallOutcome>("install_update", { onProgress: channel });
}

/** Runs `handler` when the status changes. Returns the unsubscribe function. */
export function onUpdateChanged(handler: (status: UpdateStatus) => void): Promise<() => void> {
  return listen<UpdateStatus>("update-changed", (event) => handler(event.payload));
}
