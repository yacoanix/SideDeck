/** Logic of the Devices tab: what to say about each device and which problems to raise. */

import type { DeviceInfo } from "#lib/api/config.ts";
import type { Status } from "#lib/api/status.ts";
import { type SensorProblem, sensorProblems } from "#lib/sensorSetup.ts";

export const NAME_LIMIT = 64;
/** A device with a namesake used since, and not seen for this long, is called unused. */
const STALE_SECONDS = 3 * 24 * 3600;

/** Same rule as the PC (`typed_name`): why a typed name is refused, or null. */
export function nameProblem(raw: string): "empty" | "long" | "chars" | null {
  const name = raw.trim();
  if (name === "") return "empty";
  if ([...name].length > NAME_LIMIT) return "long";
  if (/[\p{Cc}\u200b\u200e\u200f\u202a-\u202e\u2060-\u2069\ufeff]/u.test(name)) return "chars";
  return null;
}

/** How long ago a moment was, as in "5 minutes ago" or "yesterday". Both arguments in seconds. */
export function timeAgo(then: number, now: number, locale: string): string {
  const format = new Intl.RelativeTimeFormat(locale, { numeric: "auto" });
  const seconds = Math.max(0, now - then);
  if (seconds < 60) return format.format(0, "second");
  if (seconds < 3600) return format.format(-Math.floor(seconds / 60), "minute");
  // Calendar days, so that last night is "yesterday" and not "9 hours ago".
  const midnight = (s: number) => new Date(s * 1000).setHours(0, 0, 0, 0);
  const days = Math.round((midnight(now) - midnight(then)) / 86_400_000);
  if (days === 0) return format.format(-Math.floor(seconds / 3600), "hour");
  if (days < 30) return format.format(-days, "day");
  return format.format(-Math.floor(days / 30), "month");
}

const sameName = (a: DeviceInfo, b: DeviceInfo) =>
  a.name.trim().toLocaleLowerCase() === b.name.trim().toLocaleLowerCase();

/** Whether another paired device has the same name. */
export function hasNamesake(device: DeviceInfo, devices: DeviceInfo[]): boolean {
  return devices.some((other) => other.id !== device.id && sameName(device, other));
}

/**
 * Whether this looks like a leftover entry: not connected, not seen for days, and a namesake has
 * been used since. Only a label: nothing is ever removed or merged by itself.
 */
export function unused(device: DeviceInfo, devices: DeviceInfo[], now: number): boolean {
  if (device.connection || now - device.lastSeen < STALE_SECONDS) return false;
  return devices.some(
    (other) =>
      other.id !== device.id &&
      sameName(device, other) &&
      (other.connection !== null || other.lastSeen > device.lastSeen),
  );
}

/** Connected first, then the most recently seen. */
export function sortDevices(devices: DeviceInfo[]): DeviceInfo[] {
  const rank = (d: DeviceInfo) =>
    d.connection?.activity === "connected" ? 2 : d.connection ? 1 : 0;
  return [...devices].sort((a, b) => rank(b) - rank(a) || b.lastSeen - a.lastSeen);
}

/** The device paired since `known` was taken. */
export function newDevice(known: ReadonlySet<string>, devices: DeviceInfo[]) {
  return devices.find((d) => !known.has(d.id));
}

/** Time left of a code, as `m:ss`. */
export function countdown(seconds: number): string {
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

type ServiceProblem = "stopped" | "untrusted" | "appOutdated" | "accessDenied";

export type Alert =
  | { kind: "server"; message: string }
  | { kind: "noAdb" }
  | { kind: "unauthorized" }
  | { kind: "wifiFailed"; message: string }
  | { kind: "noPrivate" }
  | { kind: "sensors"; problem: SensorProblem }
  | { kind: "cpuService"; state: Exclude<ServiceProblem, "accessDenied"> }
  | { kind: "fpsService"; state: ServiceProblem };

/** The real problems, the ones worth showing above the devices. `usbWanted`: the cable is on. */
export function deviceAlerts(status: Status, usbWanted: boolean): Alert[] {
  const alerts: Alert[] = [];
  if (!status.serverRunning && status.serverError) {
    alerts.push({ kind: "server", message: status.serverError });
  }
  if (usbWanted && !status.adbAvailable) alerts.push({ kind: "noAdb" });
  if (usbWanted && status.adbDevices.some((d) => d.state === "unauthorized")) {
    alerts.push({ kind: "unauthorized" });
  }
  if (status.lan.enabled) {
    if (status.lan.error) alerts.push({ kind: "wifiFailed", message: status.lan.error });
    else if (status.lan.noPrivateNetwork) alerts.push({ kind: "noPrivate" });
  }
  const { sources } = status;
  for (const problem of sensorProblems(sources, status.pawnIo)) {
    alerts.push({ kind: "sensors", problem });
  }
  const cpu = sources.cpuService;
  if (cpu === "stopped" || cpu === "untrusted" || cpu === "appOutdated") {
    alerts.push({ kind: "cpuService", state: cpu });
  }
  const fps = sources.fpsService;
  if (fps === "stopped" || fps === "untrusted" || fps === "appOutdated" || fps === "accessDenied") {
    alerts.push({ kind: "fpsService", state: fps });
  }
  return alerts;
}
