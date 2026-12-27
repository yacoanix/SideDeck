// Update state of the editor window, shared by the banner and the settings. The PC keeps the
// facts (found version, "Later"); this adds what only matters while the window is open.
import {
  checkForUpdate,
  type CheckOutcome,
  dismissUpdate,
  installUpdate,
  onUpdateChanged,
  updateStatus,
  type UpdateStatus,
} from "#lib/api/update.ts";
import { errorMessage } from "#lib/api/status.ts";

export type UpdatePhase = "idle" | "checking" | "downloading" | "installing";

interface UpdateView {
  status: UpdateStatus | null;
  phase: UpdatePhase;
  /** 0..100 while downloading; null when the size is unknown. */
  percent: number | null;
  /** Result of the last manual check. */
  checked: CheckOutcome | null;
  /** The Windows permission prompt was declined. */
  declined: boolean;
  checkError: string;
  installError: string;
}

export const update = $state<UpdateView>({
  status: null,
  phase: "idle",
  percent: null,
  checked: null,
  declined: false,
  checkError: "",
  installError: "",
});

/** Percentage of a download; null when the total size is unknown. */
export function downloadPercent(downloaded: number, total: number | null): number | null {
  if (!total || total <= 0) return null;
  return Math.min(100, Math.round((downloaded / total) * 100));
}

async function refresh() {
  try {
    update.status = await updateStatus();
  } catch {
    // Keep the last known state; a check or install reports its own errors.
  }
}

/** Follows the PC's update state. Returns the function that stops following it. */
export function watchUpdates(): () => void {
  let off: (() => void) | undefined;
  let stopped = false;
  void onUpdateChanged((status) => (update.status = status))
    .then((fn) => (stopped ? fn() : (off = fn)))
    .catch(() => undefined);
  void refresh();
  return () => {
    stopped = true;
    off?.();
  };
}

export async function checkNow(): Promise<void> {
  if (update.phase !== "idle") return;
  update.phase = "checking";
  update.checked = null;
  update.checkError = "";
  update.declined = false;
  update.installError = "";
  try {
    update.checked = await checkForUpdate();
  } catch (e) {
    update.checkError = errorMessage(e);
  }
  await refresh();
  update.phase = "idle";
}

export async function installNow(): Promise<void> {
  if (update.phase !== "idle") return;
  update.phase = "downloading";
  update.percent = null;
  update.declined = false;
  update.installError = "";
  try {
    const outcome = await installUpdate(({ downloaded, total }) => {
      if (update.phase !== "downloading") return;
      update.percent = downloadPercent(downloaded, total);
      if (update.percent === 100) update.phase = "installing";
    });
    if (outcome === "restarting") {
      // The app is closing: stay as we are.
      update.phase = "installing";
      return;
    }
    if (outcome === "declined") update.declined = true;
    else update.checked = outcome;
  } catch (e) {
    update.installError = errorMessage(e);
  }
  update.phase = "idle";
  await refresh();
}

/** "Later": hides the offer. */
export async function later(): Promise<void> {
  if (update.phase !== "idle") return;
  update.declined = false;
  update.installError = "";
  try {
    await dismissUpdate();
  } catch {
    return;
  }
  await refresh();
}
