import { describe, expect, it } from "vitest";
import type { DeviceInfo } from "#lib/api/config.ts";
import type { Status } from "#lib/api/status.ts";
import {
  countdown,
  deviceAlerts,
  hasNamesake,
  nameProblem,
  newDevice,
  sortDevices,
  timeAgo,
  unused,
} from "./devices";

const at = (day: number, hour = 12) => new Date(2026, 11, day, hour).getTime() / 1000;
const device = (id: string, name: string, lastSeen: number): DeviceInfo => ({
  id,
  name,
  createdAt: at(1),
  lastSeen,
  lastTransport: null,
  connection: null,
});

const healthy: Status = {
  port: 47130,
  serverRunning: true,
  serverError: null,
  adbAvailable: true,
  adbDevices: [],
  pairedDevices: 0,
  pairingCodeActive: false,
  sources: {
    native: true,
    lhm: false,
    afterburner: false,
    cpuService: "ok",
    fpsService: "ok",
    gpuExperimental: false,
  },
  intelCpu: false,
  pawnIo: "current",
  lan: { enabled: false, listening: [], noPrivateNetwork: false, fingerprint: "", error: null },
  lanPort: 47131,
  discovery: false,
};

describe("devices", () => {
  it("checks typed names like the PC does", () => {
    expect(nameProblem(" Sofa ")).toBeNull();
    expect(nameProblem("  ")).toBe("empty");
    expect(nameProblem("x".repeat(65))).toBe("long");
    expect(nameProblem("\u{1F4F1}".repeat(64))).toBeNull();
    expect(nameProblem("a\u202eb")).toBe("chars");
    expect(nameProblem("a\nb")).toBe("chars");
  });

  it("says how long ago", () => {
    const now = at(20);
    expect(timeAgo(now - 10, now, "en")).toBe("now");
    expect(timeAgo(now - 300, now, "en")).toBe("5 minutes ago");
    expect(timeAgo(now - 7200, now, "en")).toBe("2 hours ago");
    expect(timeAgo(at(19, 23), now, "en")).toBe("yesterday");
    expect(timeAgo(at(15), now, "en")).toBe("5 days ago");
    expect(timeAgo(at(15) - 40 * 86_400, now, "en")).toBe("last month");
    expect(timeAgo(now - 300, now, "es")).toBe("hace 5 minutos");
  });

  it("labels an old namesake as unused and nothing else", () => {
    const now = at(20);
    const old = device("a", "SM-T220", at(10));
    const recent = device("b", "sm-t220 ", at(20));
    const other = device("c", "Phone", at(2));
    const all = [old, recent, other];
    expect(hasNamesake(old, all)).toBe(true);
    expect(hasNamesake(other, all)).toBe(false);
    expect(unused(old, all, now)).toBe(true);
    expect(unused(recent, all, now)).toBe(false);
    // Alone, however old, it is not called unused.
    expect(unused(other, all, now)).toBe(false);
    // Used a moment ago: still in use.
    expect(unused(device("a", "SM-T220", at(19)), all, now)).toBe(false);
    const connected = { ...old, connection: { activity: "resting", transport: "wifi" } } as const;
    expect(unused(connected, all, now)).toBe(false);
  });

  it("puts connected devices first, then the latest seen", () => {
    const list: DeviceInfo[] = [
      device("old", "a", at(1)),
      device("new", "b", at(9)),
      { ...device("asleep", "c", at(2)), connection: { activity: "resting", transport: "usb" } },
      { ...device("on", "d", at(1)), connection: { activity: "connected", transport: "usb" } },
    ];
    expect(sortDevices(list).map((d) => d.id)).toEqual(["on", "asleep", "new", "old"]);
  });

  it("finds the newly paired device", () => {
    const list = [device("a", "x", 1), device("b", "y", 2)];
    expect(newDevice(new Set(["a"]), list)?.id).toBe("b");
    expect(newDevice(new Set(["a", "b"]), list)).toBeUndefined();
  });

  it("writes the time left", () => {
    expect(countdown(120)).toBe("2:00");
    expect(countdown(65)).toBe("1:05");
    expect(countdown(0)).toBe("0:00");
  });

  it("raises nothing when all is well, waiting states included", () => {
    expect(deviceAlerts(healthy, true)).toEqual([]);
    const waiting: Status = {
      ...healthy,
      sources: { ...healthy.sources, cpuService: "waiting", fpsService: "waiting" },
    };
    expect(deviceAlerts(waiting, true)).toEqual([]);
  });

  it("raises the real problems only", () => {
    const broken: Status = {
      ...healthy,
      serverRunning: false,
      serverError: "port in use",
      adbAvailable: false,
      pawnIo: "missing",
      lan: { ...healthy.lan, enabled: true, noPrivateNetwork: true },
      sources: { ...healthy.sources, fpsService: "accessDenied" },
    };
    expect(deviceAlerts(broken, true).map((a) => a.kind)).toEqual([
      "server",
      "noAdb",
      "noPrivate",
      "sensors",
      "fpsService",
    ]);
    // Without the cable wanted, a missing adb is nobody's problem.
    expect(deviceAlerts(broken, false).map((a) => a.kind)).not.toContain("noAdb");
  });
});
