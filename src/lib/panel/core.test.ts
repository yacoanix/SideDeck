import { readFileSync } from "node:fs";
import vm from "node:vm";
import { describe, expect, it } from "vitest";

/* The panel's pure logic (panel/core.js): sensor mapping, smoothing, rolling counters, grid
 * placement and number sizing. The file is loaded as is, the way the browser loads it. */

interface Row {
  kind: "num" | "multi" | "flags" | "text";
  dec: number;
  unit: string;
  get: (snap: unknown) => unknown;
}
interface Counter {
  cur: number | null;
  shown: string | null;
}
interface Manager {
  create(tn: { nodeValue: string }, dec: number, pre?: string, suf?: string): Counter;
  set(c: Counter, v: number | null, suf?: string, snap?: boolean): void;
  clear(): void;
  inFlight(): number;
  writes(): number;
}
interface Core {
  shiftPath(radius: number): [number, number][];
  shiftRadius(dpr: number): number;
  SETTINGS: {
    animMs: number;
    rolling: boolean;
    numFps: number;
    emaAlpha: number;
    ease: string;
  };
  STRINGS: Record<string, Record<string, string>>;
  SENSORS: Record<string, Row>;
  resolve(
    snap: unknown,
    now?: Date,
  ): { v: Record<string, unknown>; max: Record<string, number | null> };
  clockText(d: Date): string;
  isImageId(v: unknown): boolean;
  imageUri(data: unknown): string | null;
  ema(prev: number | null, next: number | null, alpha: number): number | null;
  makeSmoother(alpha: number): (v: Record<string, unknown>) => Record<string, unknown>;
  fmt(v: number | null, dec: number): string;
  widestChars(min: number, max: number, dec: number): number;
  counterAt(from: number, to: number, t0: number, dur: number, now: number, ease?: string): number;
  applyAnimation(settings: Core["SETTINGS"], name: string): string;
  follow(shown: number | null, next: number, step: number): number;
  turnStep(radius: number): number;
  lengthStep(length: number): number;
  makeCounters(
    settings: Core["SETTINGS"],
    raf: (f: (t: number) => void) => number,
    clock: () => number,
  ): Manager;
  frac(v: number | null, min: number, max: number): number;
  zoneOf(v: number | null, warn?: number | null, red?: number | null): string;
  niceStep(range: number): number;
  arcPath(r: number, a0: number, a1: number, cx: number, cy: number): string;
  needleAngle(f: number): number;
  sparkPath(buf: (number | null)[], min: number, max: number, w: number, h: number): string;
  ledsLit(f: number, n: number): number;
  place(
    item: { x?: number | null; y?: number | null; w?: number | null; h?: number | null },
    index: number,
    columns: number,
  ): { x: number; y: number; w: number; h: number };
  cssArea(p: { x: number; y: number; w: number; h: number }): { column: string; row: string };
  fitFont(w: number, h: number, chars: number, unit: string, unitChars: number): number;
  samePlace(
    list: unknown[],
    pageId: string,
    folderIds: string[],
    fallback: number,
  ): { index: number; folders: { id: string }[] };
}

const root = new URL("../../../", import.meta.url);

function load(): Core {
  const sandbox: Record<string, unknown> = {};
  sandbox.window = sandbox;
  vm.runInNewContext(readFileSync(new URL("panel/core.js", root), "utf8"), sandbox);
  return sandbox.SDCore as Core;
}
const C = load();

const snapshot = {
  gpu: {
    name: "GeForce",
    temp: 71.4,
    load: 98,
    coreClock: 2100,
    memClock: 10500,
    power: 210,
    vramUsed: 7168,
    vramTotal: 12288,
    fanPct: 58,
    fanRpm: 1450,
    limits: { power: true, temp: false, voltage: null, noLoad: true },
  },
  cpu: {
    name: "Ryzen",
    temp: 55,
    load: 34,
    clock: 4400,
    power: 80,
    cores: [
      { load: 10, temp: 50, clock: 4000 },
      { load: 90, temp: null, clock: null },
    ],
  },
  ram: { usedMb: 18432, totalMb: 32768 },
  fps: { value: 144, app: "game.exe" },
  system: {
    diskRead: 12,
    diskWrite: 3,
    netDown: 90,
    netUp: 5,
    uptimeHours: 30.5,
    disks: [
      { drive: "D:", freeGb: 500, totalGb: 1000, system: false },
      { drive: "C:", freeGb: 100, totalGb: 400, system: true },
    ],
  },
};

describe("sensor table", () => {
  it("lists exactly the ids, kinds, decimals and units of the Rust catalogue", () => {
    const rust = readFileSync(new URL("src-tauri/src/sensors/catalog.rs", root), "utf8");
    const rows = [
      ...rust.matchAll(
        /^\s+\w+,\s+"([^"]+)",\s+\w+,\s+(\w+),\s+"([^"]*)",\s+[\d.]+,\s+[\d.]+,\s+(\d+),\s+(?:true|false);/gm,
      ),
    ].map((m) => ({
      id: m[1],
      kind: m[2].toLowerCase(),
      unit: m[3].replace(/\\u\{b0\}/g, "\u00b0"),
      dec: Number(m[4]),
    }));
    expect(rows.length).toBeGreaterThan(30);
    expect(Object.keys(C.SENSORS).sort()).toEqual(rows.map((r) => r.id).sort());
    for (const r of rows) {
      const row = C.SENSORS[r.id];
      expect({ kind: row.kind, dec: row.dec, unit: row.unit }, r.id).toEqual({
        kind: r.kind,
        dec: r.dec,
        unit: r.unit,
      });
    }
  });

  it("maps the snapshot, converting memory to GB and exposing the real totals", () => {
    const { v, max } = C.resolve(snapshot, new Date(2026, 0, 1, 9, 5));
    expect(v["gpu.temp"]).toBe(71.4);
    expect(v["gpu.clock"]).toBe(2100);
    expect(v["gpu.fan"]).toBe(58);
    expect(v["gpu.fanrpm"]).toBe(1450);
    expect(v["gpu.vram"]).toBe(7);
    expect(v["ram"]).toBe(18);
    expect(max["ram"]).toBe(32);
    expect(max["gpu.vram"]).toBe(12);
    expect(v["gpu.name"]).toBe("GeForce");
    expect(v["fps"]).toBe(144);
    expect(v["fps.app"]).toBe("game.exe");
    expect(v["cpu.cores"]).toEqual([10, 90]);
    expect(v["cpu.cores.temp"]).toEqual([50, null]);
    expect(v["sys.dr"]).toBe(12);
    expect(v["sys.nd"]).toBe(90);
    expect(v["sys.up"]).toBe(30.5);
    expect(v["sys.free"]).toBe(100); // the system drive, not the first one
    expect(v["sys.disks"]).toEqual([50, 75]);
  });

  it("reads the average and the 1% low, and shows nothing without them", () => {
    const measured = C.resolve({ fps: { value: 144, avg: 130.5, low: 92 } }).v;
    expect([measured["fps.avg"], measured["fps.low"]]).toEqual([130.5, 92]);
    const fallback = C.resolve({ fps: { value: 60, avg: null, low: null } }).v;
    expect([fallback["fps.avg"], fallback["fps.low"]]).toEqual([null, null]);
  });

  it("shows the limits like the old screen: idle only explains an empty list", () => {
    expect(C.resolve(snapshot).v["gpu.limits"]).toEqual({
      power: true,
      temp: false,
      volt: false,
      idle: false,
    });
    const idle = { gpu: { limits: { power: false, temp: false, voltage: false, noLoad: true } } };
    expect(C.resolve(idle).v["gpu.limits"]).toMatchObject({ idle: true, power: false });
    const unknown = { gpu: { limits: { power: null, temp: null, voltage: null, noLoad: null } } };
    expect(C.resolve(unknown).v["gpu.limits"]).toBeNull();
  });

  it("returns null for unavailable sensors and survives missing or odd snapshots", () => {
    for (const bad of [null, undefined, {}, { gpu: null, cpu: 5, system: { disks: "x" } }]) {
      const { v, max } = C.resolve(bad);
      expect(v["gpu.temp"]).toBeNull();
      expect(v["ram"]).toBeNull();
      expect(v["cpu.cores"] === null || Array.isArray(v["cpu.cores"])).toBe(true);
      expect(v["sys.free"]).toBeNull();
      expect(max["ram"]).toBeNull();
    }
    const { v } = C.resolve({ gpu: { temp: Number.NaN, load: "9" } });
    expect(v["gpu.temp"]).toBeNull();
    expect(v["gpu.load"]).toBeNull();
    for (const id of ["fps.low01", "fps.ft", "gpu.hot", "cpu.pkg"]) {
      expect(C.resolve(snapshot).v[id], id).toBeNull();
    }
  });

  it("takes sys.clock from the tablet clock as HH:MM", () => {
    expect(C.resolve(snapshot, new Date(2026, 0, 1, 7, 3)).v["sys.clock"]).toBe("07:03");
    expect(C.clockText(new Date(2026, 5, 1, 23, 59))).toBe("23:59");
    expect(C.resolve(null).v["sys.clock"]).toMatch(/^\d\d:\d\d$/);
  });
});

describe("data smoothing", () => {
  it("is an exponential moving average that starts at the first value", () => {
    expect(C.ema(null, 100, 0.5)).toBe(100);
    expect(C.ema(100, 50, 0.5)).toBe(75);
    expect(C.ema(100, 50, 1)).toBe(50);
    expect(C.ema(100, null, 0.5)).toBeNull();
  });

  it("smooths numeric sensors and cores but not the lows, the limits or text", () => {
    const smooth = C.makeSmoother(0.5);
    const first = smooth({
      "gpu.temp": 60,
      "cpu.cores": [0, 100],
      "fps.low": 50,
      "gpu.limits": { power: true },
      "gpu.name": "A",
    });
    const second = smooth({
      "gpu.temp": 80,
      "cpu.cores": [100, 100],
      "fps.low": 90,
      "gpu.limits": { power: false },
      "gpu.name": "B",
    });
    expect(first["gpu.temp"]).toBe(60);
    expect(second["gpu.temp"]).toBe(70);
    expect(second["cpu.cores"]).toEqual([50, 100]);
    expect(second["fps.low"]).toBe(90);
    expect(second["gpu.limits"]).toEqual({ power: false });
    expect(second["gpu.name"]).toBe("B");
  });

  it("restarts after a gap and when the number of cores changes", () => {
    const smooth = C.makeSmoother(0.5);
    smooth({ fps: 100, "cpu.cores": [10, 10] });
    expect(smooth({ fps: null, "cpu.cores": [10, 10] }).fps).toBeNull();
    expect(smooth({ fps: 40, "cpu.cores": [50, 50, 50] })).toMatchObject({
      fps: 40,
      "cpu.cores": [50, 50, 50],
    });
  });
});

describe("rolling counters", () => {
  function harness(patch: Partial<Core["SETTINGS"]> = {}) {
    const settings = { ...C.SETTINGS, animMs: 1000, rolling: true, numFps: 30, ...patch };
    let now = 0;
    let queued: ((t: number) => void) | null = null;
    let frames = 0;
    const m = C.makeCounters(
      settings,
      (f) => ((queued = f), 1),
      () => now,
    );
    const tn = { nodeValue: "" };
    return {
      m,
      tn,
      settings,
      at(t: number) {
        now = t;
      },
      /** Runs one display frame at time `t` if the loop is alive. */
      frame(t: number) {
        now = t;
        const f = queued;
        queued = null;
        if (f) {
          frames++;
          f(t);
        }
      },
      alive: () => queued !== null,
      frames: () => frames,
    };
  }

  it("interpolates linearly between the old and the new value", () => {
    expect(C.counterAt(0, 100, 0, 1000, 250)).toBe(25);
    expect(C.counterAt(0, 100, 0, 1000, 2000)).toBe(100);
    expect(C.counterAt(100, 0, 500, 1000, 0)).toBe(100);
    expect(C.counterAt(10, 20, 0, 0, 0)).toBe(20);
  });

  it("starts no roll when the text would not change, and keeps no drift", () => {
    const h = harness();
    const c = h.m.create(h.tn, 0, "", " W");
    h.m.set(c, 28);
    h.m.set(c, 28.3);
    expect(h.m.inFlight()).toBe(0);
    expect(h.alive()).toBe(false);
    expect(h.m.writes()).toBe(1);
    // Small steps add up: the comparison is with the text on screen.
    h.m.set(c, 28.45);
    h.m.set(c, 28.6);
    expect(h.m.inFlight()).toBe(1);
    h.frame(1000);
    expect(h.tn.nodeValue).toBe("29 W");
  });

  it("ends the loop as soon as the text reads like the target", () => {
    const h = harness();
    const c = h.m.create(h.tn, 0);
    h.m.set(c, 45);
    h.m.set(c, 46);
    h.frame(200);
    expect(h.alive()).toBe(true);
    h.frame(600); // 45.6 already reads "46"
    expect(h.tn.nodeValue).toBe("46");
    expect(h.alive()).toBe(false);
  });

  it("stops a roll that is retargeted to the text on screen", () => {
    const h = harness();
    const c = h.m.create(h.tn, 0);
    h.m.set(c, 10);
    h.m.set(c, 20);
    h.frame(500);
    expect(h.tn.nodeValue).toBe("15");
    h.m.set(c, 15.2);
    expect(h.m.inFlight()).toBe(0);
    expect(h.tn.nodeValue).toBe("15");
  });

  it("jumps on the first value, then rolls over animMs and stops the loop", () => {
    const h = harness();
    const c = h.m.create(h.tn, 0, "", " %");
    h.m.set(c, 10);
    expect(h.tn.nodeValue).toBe("10 %");
    expect(h.alive()).toBe(false);
    h.at(0);
    h.m.set(c, 50);
    expect(h.alive()).toBe(true);
    h.frame(500);
    expect(h.tn.nodeValue).toBe("30 %");
    h.frame(1000);
    expect(h.tn.nodeValue).toBe("50 %");
    expect(h.m.inFlight()).toBe(0);
    expect(h.alive()).toBe(false);
  });

  it("is capped at numFps and writes text only when the rounded value changes", () => {
    const h = harness({ numFps: 30 });
    const c = h.m.create(h.tn, 0);
    h.m.set(c, 0);
    h.at(0);
    h.m.set(c, 3); // 3 units in 1 s: the rounded text changes only 3 times
    const writesBefore = h.m.writes();
    let ticks = 0;
    for (let t = 0; t <= 1000; t += 1000 / 60) {
      h.frame(t);
      ticks++;
    }
    expect(ticks).toBeGreaterThan(55);
    expect(h.frames()).toBeLessThanOrEqual(61);
    expect(h.m.writes() - writesBefore).toBe(3);
    expect(h.tn.nodeValue).toBe("3");
  });

  it("processes at most numFps frames per second of the shared loop", () => {
    for (const fps of [30, 20, 10]) {
      const h = harness({ numFps: fps });
      const c = h.m.create(h.tn, 1);
      h.m.set(c, 0);
      h.at(0);
      h.m.set(c, 1000);
      let work = 0;
      let last = h.m.writes();
      for (let t = 0; t <= 1000; t += 1000 / 60) {
        h.frame(t);
        if (h.m.writes() !== last) {
          work++;
          last = h.m.writes();
        }
      }
      expect(work, `${fps} fps`).toBeLessThanOrEqual(fps + 1);
      expect(work, `${fps} fps`).toBeGreaterThanOrEqual(fps - 2);
    }
  });

  it("restarts from where it is when the target changes mid-flight", () => {
    const h = harness();
    const c = h.m.create(h.tn, 0);
    h.m.set(c, 0);
    h.at(0);
    h.m.set(c, 100);
    h.frame(500);
    expect(c.cur).toBe(50);
    h.at(500);
    h.m.set(c, 0);
    h.frame(1000);
    expect(c.cur).toBe(25);
  });

  it("jumps without rolling when rolling is off, animMs is 0, or snap is requested", () => {
    for (const patch of [{ rolling: false }, { animMs: 0 }]) {
      const h = harness(patch);
      const c = h.m.create(h.tn, 0);
      h.m.set(c, 1);
      h.m.set(c, 90);
      expect(h.tn.nodeValue).toBe("90");
      expect(h.alive()).toBe(false);
    }
    const h = harness();
    const c = h.m.create(h.tn, 0);
    h.m.set(c, 1);
    h.m.set(c, 90, undefined, true);
    expect(h.tn.nodeValue).toBe("90");
    expect(h.alive()).toBe(false);
  });

  it("shows -- for an unavailable value and resumes with a jump", () => {
    const h = harness();
    const c = h.m.create(h.tn, 0, "", " W");
    h.m.set(c, 5);
    h.m.set(c, null);
    expect(h.tn.nodeValue).toBe("-- W");
    h.m.set(c, 70);
    expect(h.tn.nodeValue).toBe("70 W");
  });

  it("rewrites the text when only the suffix changes", () => {
    const h = harness();
    const c = h.m.create(h.tn, 1, "", " / 32.0 GB");
    h.m.set(c, 18.2);
    h.m.set(c, 18.2, " / 31.9 GB");
    expect(h.tn.nodeValue).toBe("18.2 / 31.9 GB");
  });

  it("forgets counters in flight when the layout is rebuilt", () => {
    const h = harness();
    const c = h.m.create(h.tn, 0);
    h.m.set(c, 0);
    h.at(0);
    h.m.set(c, 10);
    expect(h.m.inFlight()).toBe(1);
    h.m.clear();
    expect(h.m.inFlight()).toBe(0);
  });
});

describe("perceptible movement", () => {
  it("draws the first value exactly and every change while nothing is measured", () => {
    expect(C.follow(null, 0.3, 0.5)).toBe(0.3);
    expect(C.follow(10, 10.001, C.turnStep(0))).toBe(10.001);
    expect(C.follow(0.2, 0.2001, C.lengthStep(0))).toBe(0.2001);
  });

  it("stays put under one step and moves from one step on", () => {
    expect(C.follow(10, 10.4, 0.5)).toBe(10);
    expect(C.follow(10, 9.6, 0.5)).toBe(10);
    expect(C.follow(10, 10.5, 0.5)).toBe(10.5);
    expect(C.follow(10, 7, 0.5)).toBe(7);
  });

  it("is one pixel of the needle tip or of the bar", () => {
    // Turning by the step moves a tip 140 px from the pivot along 1 px of arc.
    expect((C.turnStep(140) * Math.PI * 140) / 180).toBeCloseTo(1, 10);
    expect(C.lengthStep(800) * 800).toBe(1);
  });

  it("never lets a slow drift build up", () => {
    let shown: number | null = null;
    let moves = 0;
    for (let i = 0; i <= 1000; i++) {
      const sample = 20 + i * 0.01; // every step is far below the threshold
      const next = C.follow(shown, sample, 0.25);
      if (next !== shown) moves++;
      shown = next;
      expect(Math.abs(sample - shown)).toBeLessThan(0.25);
    }
    expect(moves).toBeGreaterThan(30);
    expect(moves).toBeLessThan(45);
  });
});

describe("grid placement", () => {
  it("places an element with x, y, w and h exactly there", () => {
    const p = C.place({ x: 4, y: 2, w: 4, h: 1 }, 7, 12);
    expect(p).toEqual({ x: 4, y: 2, w: 4, h: 1 });
    expect(C.cssArea(p)).toEqual({ column: "5 / span 4", row: "3 / span 1" });
  });

  it("puts legacy buttons in the next cell by index", () => {
    expect(C.place({}, 0, 4)).toEqual({ x: 0, y: 0, w: 1, h: 1 });
    expect(C.place({}, 5, 4)).toEqual({ x: 1, y: 1, w: 1, h: 1 });
    expect(C.place({ x: null, y: null, w: null, h: null }, 3, 4)).toEqual({
      x: 3,
      y: 0,
      w: 1,
      h: 1,
    });
    expect(C.place({ x: 1, y: 1 }, 2, 3)).toEqual({ x: 2, y: 0, w: 1, h: 1 }); // partial: by index
  });

  it("ignores nonsense placements instead of breaking the grid", () => {
    for (const bad of [
      { x: -1, y: 0, w: 1, h: 1 },
      { x: 0, y: 0, w: 0, h: 1 },
      { x: 0.5, y: 0, w: 1, h: 1 },
    ]) {
      expect(C.place(bad, 1, 4)).toEqual({ x: 1, y: 0, w: 1, h: 1 });
    }
    expect(C.place({}, 3, 0)).toEqual({ x: 0, y: 3, w: 1, h: 1 }); // zero columns count as one
  });
});

describe("number sizing", () => {
  it("fits the widest value into the box, limited by width or by height", () => {
    // 3 tabular digits at 0.6 em: 90 px wide gives 50 px; 40 px of height is the tighter limit.
    expect(C.fitFont(90, 200, 3, "", 0)).toBe(50);
    expect(C.fitFont(500, 40, 3, "", 0)).toBe(40);
  });

  it("leaves room for the unit beside or below the value", () => {
    const plain = C.fitFont(120, 60, 4, "", 0);
    expect(C.fitFont(120, 60, 4, "inline", 3)).toBeLessThan(plain);
    expect(C.fitFont(500, 60, 4, "below", 3)).toBeLessThan(C.fitFont(500, 60, 4, "", 0));
  });

  it("stays within sane bounds for empty or huge boxes", () => {
    expect(C.fitFont(0, 0, 3, "", 0)).toBe(10);
    expect(C.fitFont(1e6, 1e6, 1, "", 0)).toBe(220);
  });

  it("counts characters from the range and the decimals", () => {
    expect(C.widestChars(0, 240, 0)).toBe(3);
    expect(C.widestChars(0, 32, 1)).toBe(4);
    expect(C.widestChars(0, 5, 0)).toBe(2);
  });
});

describe("geometry helpers", () => {
  it("places the value on its scale and picks the zone", () => {
    expect(C.frac(50, 0, 200)).toBe(0.25);
    expect(C.frac(500, 0, 200)).toBe(1);
    expect(C.frac(null, 0, 200)).toBe(0);
    expect(C.zoneOf(90, 70, 85)).toBe("hot");
    expect(C.zoneOf(75, 70, 85)).toBe("cau");
    expect(C.zoneOf(10, 70, 85)).toBe("");
    expect(C.zoneOf(90, null, null)).toBe("");
    expect(C.zoneOf(null, 1, 2)).toBe("");
  });

  it("sweeps the dial 270 degrees and picks readable tick steps", () => {
    expect(C.needleAngle(0)).toBe(135);
    expect(C.needleAngle(1)).toBe(405);
    expect(C.niceStep(100)).toBe(20);
    expect(C.niceStep(3000)).toBe(1000);
    expect(C.arcPath(90, 135, 405, 100, 100)).toMatch(/^M[\d. -]+A90 90 0 1 1 [\d. -]+$/);
  });

  it("lights LEDs and draws sparklines inside their box", () => {
    expect(C.ledsLit(0.5, 12)).toBe(6);
    expect(C.ledsLit(2, 12)).toBe(12);
    expect(C.ledsLit(-1, 12)).toBe(0);
    const d = C.sparkPath([0, 50, null, 100], 0, 100, 120, 40);
    expect(d.startsWith("M0.0 38.0L40.0 20.0L80.0 20.0L120.0 2.0")).toBe(true);
  });
});

describe("animation modes", () => {
  it("apply the three presets and fall back to continuous", () => {
    const s = { ...C.SETTINGS };
    expect(C.applyAnimation(s, "smooth")).toBe("smooth");
    expect(s).toMatchObject({ animMs: 600, rolling: true, numFps: 15, ease: "ease-out" });
    expect(C.applyAnimation(s, "off")).toBe("off");
    expect(s).toMatchObject({ animMs: 0, rolling: false });
    for (const bad of ["bogus", undefined, null, "toString", "__proto__"]) {
      expect(C.applyAnimation(s, bad as string), String(bad)).toBe("continuous");
      expect(s).toMatchObject({ animMs: 1000, rolling: true, numFps: 30, ease: "linear" });
    }
  });

  it("ease-out moves faster at the start than linear does", () => {
    expect(C.counterAt(0, 100, 0, 1000, 500, "linear")).toBe(50);
    expect(C.counterAt(0, 100, 0, 1000, 500, "ease-out")).toBeGreaterThan(80);
    expect(C.counterAt(0, 100, 0, 1000, 1000, "ease-out")).toBe(100);
  });
});

describe("panel strings", () => {
  it("keep English and Spanish in sync", () => {
    expect(Object.keys(C.STRINGS.es).sort()).toEqual(Object.keys(C.STRINGS.en).sort());
    for (const lang of ["en", "es"]) {
      for (const [key, text] of Object.entries(C.STRINGS[lang])) {
        expect(text.length, `${lang}.${key}`).toBeGreaterThan(0);
      }
    }
  });
});

describe("button image validation", () => {
  const png = "iVBORw0KGgoAAAANSUhEUgAA";

  it("accepts only 64 lowercase hex characters as an id", () => {
    expect(C.isImageId("0f".repeat(32))).toBe(true);
    for (const bad of ["", "0F".repeat(32), "a".repeat(63), '"]'.repeat(32), "../x", 5, null]) {
      expect(C.isImageId(bad)).toBe(false);
    }
  });

  it("builds a data URI only from base64 of a PNG", () => {
    expect(C.imageUri(png)).toBe(`data:image/png;base64,${png}`);
    for (const bad of [
      "",
      5,
      undefined,
      "PHN2Zz4=", // an SVG
      `${png}"`,
      `${png}<a>=`,
      `${png}A`,
      png + "AAAA".repeat(100000),
    ]) {
      expect(C.imageUri(bad)).toBeNull();
    }
  });
});

describe("pixel shift path", () => {
  it("is closed, moves one pixel at a time and reaches every edge", () => {
    for (const r of [4, 6, 9]) {
      const path = C.shiftPath(r);
      expect(path).toHaveLength(8 * r);
      expect(new Set(path.map(String)).size).toBe(8 * r);
      path.forEach(([x, y], i) => {
        const [nx, ny] = path[(i + 1) % path.length]; // the last step returns to the start
        expect(Math.abs(nx - x) + Math.abs(ny - y)).toBe(1);
      });
      for (const axis of [0, 1]) {
        const values = path.map((p) => p[axis]);
        expect([Math.min(...values), Math.max(...values)]).toEqual([-r, r]);
      }
    }
  });

  it("keeps the amplitude of 3 CSS px with a floor of 4 device pixels", () => {
    expect([1, 1.33125, 3].map((d) => C.shiftRadius(d))).toEqual([4, 4, 9]);
  });
});

describe("a new layout while the user is somewhere", () => {
  const inner = { id: "inner", buttons: [] };
  const outer = { id: "outer", buttons: [{ action: { kind: "folder", pages: [inner] } }] };
  const first = { id: "one", buttons: [{ action: { kind: "folder", pages: [outer] } }] };
  const second = { id: "two", buttons: [] };

  it("stays on the same page even when it moved", () => {
    expect(C.samePlace([second, first], "one", [], 0).index).toBe(1);
    expect(C.samePlace([first, second], "gone", [], 1).index).toBe(1);
  });

  it("keeps the open folders that still exist", () => {
    const place = C.samePlace([first, second], "one", ["outer", "inner"], 0);
    expect(place.folders.map((f) => f.id)).toEqual(["outer", "inner"]);
    expect(C.samePlace([first], "one", ["outer", "gone"], 0).folders).toHaveLength(1);
    expect(C.samePlace([second], "two", ["outer"], 0).folders).toHaveLength(0);
  });
});
