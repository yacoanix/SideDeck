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
import { t } from "#lib/i18n/index.ts";

/** Element id of the update section in the settings. */
export const UPDATE_SECTION_ID = "update-settings";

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

/** An install is running, started here or by an earlier editor window. */
export function isInstalling(view: UpdateView = update): boolean {
  return view.phase === "downloading" || view.phase === "installing" || !!view.status?.installing;
}

export type UpdateNotice =
  "none" | "checking" | "installing" | "available" | "upToDate" | "unavailable";

/**
 * What the settings show next to the check button; errors are reported besides it. A found
 * version is offered even after "Later", which only hides the banner.
 */
export function updateNotice(view: UpdateView = update): UpdateNotice {
  if (isInstalling(view)) return "installing";
  if (view.phase === "checking") return "checking";
  if (view.status?.version) return "available";
  if (view.checked === "upToDate" || view.checked === "unavailable") return view.checked;
  return "none";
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
  if (update.phase !== "idle" || isInstalling()) return;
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

/** Runs before an install, which restarts the app: resolves to `false` when something would be
 * lost, and the install does not start. */
let beforeInstall: () => Promise<boolean> = async () => true;

export function setBeforeInstall(hook: () => Promise<boolean>): void {
  beforeInstall = hook;
}

export async function installNow(): Promise<void> {
  if (update.phase !== "idle" || isInstalling()) return;
  update.phase = "downloading";
  update.percent = null;
  update.declined = false;
  update.installError = "";
  try {
    if (!(await beforeInstall())) {
      update.installError = t("update.unsaved");
      update.phase = "idle";
      return;
    }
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
