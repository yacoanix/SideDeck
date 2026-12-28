import { readFileSync } from "node:fs";
import vm from "node:vm";
import { describe, expect, it } from "vitest";

/* A change of only a few pixels or digits is written that many times instead of being animated on
 * every frame, and power saving writes everything in at most ten steps a second. */

const read = (name: string) =>
  readFileSync(new URL(`../../../panel/${name}`, import.meta.url), "utf8");

/* Timers and time driven by hand. */
function clockwork() {
  let now = 0;
  let next = 1;
  const timers = new Map<number, { run: () => void; due: number }>();
  return {
    timers,
    now: () => now,
    later(run: () => void, ms: number) {
      timers.set(next, { run, due: now + ms });
      return next++;
    },
    cancel: (id: number) => void timers.delete(id),
    advance(to: number) {
      for (;;) {
        const first = [...timers].sort((a, b) => a[1].due - b[1].due)[0];
        if (!first || first[1].due > to) break;
        timers.delete(first[0]);
        now = first[1].due;
        first[1].run();
      }
      now = to;
    },
  };
}

interface Settings {
  animMs: number;
  rolling: boolean;
  numFps: number;
  ease: string;
  saving: boolean;
}
interface Stepper {
  move(owner: object, n: number, run: (p: number) => void): void;
  stop(owner: object): void;
  clear(): void;
  pending(): number;
}
interface Counter {
  cur: number | null;
}
interface Core {
  SETTINGS: Settings;
  stepsFor(settings: Settings, units: number): number;
  makeStepper(
    settings: Settings,
    later: (f: () => void, ms: number) => number,
    cancel: (id: number) => void,
    clock: () => number,
  ): Stepper;
  makeCounters(
    settings: Settings,
    raf: (f: (t: number) => void) => number,
    clock: () => number,
    stepper: Stepper,
  ): {
    create(tn: { nodeValue: string }, dec: number): Counter;
    set(c: Counter, v: number | null): void;
    inFlight(): number;
    writes(): number;
  };
}

const sandbox: Record<string, unknown> = {};
sandbox.window = sandbox;
vm.runInNewContext(read("core.js"), sandbox);
const C = sandbox.SDCore as Core;

const settings = (patch: Partial<Settings> = {}): Settings => ({ ...C.SETTINGS, ...patch });

describe("steps of a change", () => {
  it("writes a short move about once per pixel and leaves a long one continuous", () => {
    const s = settings();
    expect([1, 1.5, 3, 7, 16].map((u) => C.stepsFor(s, u))).toEqual([1, 2, 4, 8, 16]);
    expect(C.stepsFor(s, 17)).toBe(0);
    expect(C.stepsFor(s, Infinity)).toBe(0);
  });

  it("keeps the curve of the smooth mode and nothing moves in steps with animation off", () => {
    expect(C.stepsFor(settings({ ease: "ease-out" }), 2)).toBe(0);
    expect(C.stepsFor(settings({ animMs: 0 }), 2)).toBe(0);
  });

  it("steps every change, ten at most, while saving power", () => {
    const s = settings({ saving: true });
    expect([1, 3, 8, 400].map((u) => C.stepsFor(s, u))).toEqual([1, 5, 10, 10]);
    expect(C.stepsFor({ ...s, ease: "ease-out" }, 400)).toBe(10);
  });
});

describe("stepper", () => {
  function harness(patch: Partial<Settings> = {}) {
    const time = clockwork();
    const stepper = C.makeStepper(settings(patch), time.later, time.cancel, time.now);
    const seen: [number, number][] = [];
    const run = (p: number) => seen.push([time.now(), p]);
    return { time, stepper, seen, run };
  }

  it("writes a single step at once and sets no timer", () => {
    const h = harness();
    h.stepper.move({}, 1, h.run);
    expect(h.seen).toEqual([[0, 1]]);
    expect(h.time.timers.size).toBe(0);
  });

  it("spaces the steps over one animation and then stops", () => {
    const h = harness();
    h.stepper.move({}, 4, h.run);
    h.time.advance(5000);
    expect(h.seen).toEqual([
      [0, 0.25],
      [250, 0.5],
      [500, 0.75],
      [750, 1],
    ]);
    expect(h.stepper.pending()).toBe(0);
    expect(h.time.timers.size).toBe(0);
  });

  it("puts the writes of moves started together on the same instants", () => {
    const h = harness();
    h.stepper.move({}, 2, h.run);
    h.time.advance(5);
    h.stepper.move({}, 4, h.run);
    h.time.advance(5000);
    const instants = new Set(h.seen.map(([t]) => t).filter((t) => t > 5));
    expect([...instants]).toEqual([250, 500, 750]);
  });

  it("drops what an owner had left when it moves again or stops", () => {
    const h = harness();
    const owner = {};
    h.stepper.move(owner, 4, h.run);
    h.stepper.move(owner, 1, h.run);
    h.stepper.move(owner, 4, h.run);
    h.stepper.stop(owner);
    h.seen.length = 0;
    h.time.advance(5000);
    expect(h.seen).toEqual([]);
    expect(h.time.timers.size).toBe(0);
  });
});

describe("counters in steps", () => {
  function harness() {
    const time = clockwork();
    const s = settings();
    let frames = 0;
    const stepper = C.makeStepper(s, time.later, time.cancel, time.now);
    const m = C.makeCounters(s, () => ++frames, time.now, stepper);
    const tn = { nodeValue: "" };
    const counter = m.create(tn, 0);
    m.set(counter, 40);
    return { time, m, tn, counter, frames: () => frames };
  }

  it("shows a change of one digit at once, without a frame loop", () => {
    const h = harness();
    h.m.set(h.counter, 41);
    expect(h.tn.nodeValue).toBe("41");
    expect(h.frames()).toBe(0);
    expect(h.time.timers.size).toBe(0);
  });

  it("counts a few digits on the shared timer", () => {
    const h = harness();
    h.m.set(h.counter, 44);
    expect(h.tn.nodeValue).toBe("41");
    h.time.advance(1000);
    expect(h.tn.nodeValue).toBe("44");
    expect(h.m.writes()).toBe(5);
    expect(h.frames()).toBe(0);
  });

  it("rolls a long way on the frame loop", () => {
    const h = harness();
    h.m.set(h.counter, 90);
    expect(h.m.inFlight()).toBe(1);
    expect(h.frames()).toBe(1);
  });

  it("forgets the steps left when the value goes away", () => {
    const h = harness();
    h.m.set(h.counter, 44);
    h.m.set(h.counter, null);
    h.time.advance(1000);
    expect(h.tn.nodeValue).toBe("--");
  });
});

describe("indicators in steps", () => {
  interface Node {
    children: Node[];
    style: Record<string, string>;
    attrs: Record<string, string>;
  }
  function load() {
    const time = clockwork();
    const transforms: string[] = [];
    const mk = () => {
      const style: Record<string, unknown> = { setProperty() {} };
      let transform = "";
      Object.defineProperty(style, "transform", {
        get: () => transform,
        set: (v: string) => {
          transform = v;
          if (v.startsWith("rotate")) transforms.push(v);
        },
      });
      const node: Record<string, unknown> = {
        children: [] as unknown[],
        style,
        attrs: {},
        classList: { toggle() {}, add() {}, remove() {} },
        appendChild(c: unknown) {
          (node.children as unknown[]).push(c);
          return c;
        },
        setAttribute(k: string, v: string) {
          (node.attrs as Record<string, string>)[k] = v;
        },
        getBoundingClientRect: () => ({ width: 200, height: 200 }),
      };
      return node;
    };
    const page: Record<string, unknown> = {
      document: {
        createElement: mk,
        createElementNS: () => mk(),
        createTextNode: (t: string) => ({ nodeValue: t }),
        documentElement: mk(),
      },
      requestAnimationFrame: () => 0,
      performance: { now: time.now },
      setTimeout: time.later,
      clearTimeout: time.cancel,
      devicePixelRatio: 1,
    };
    page.window = page;
    for (const file of ["core.js", "faces.js", "indicators.js"]) {
      vm.runInNewContext(read(file), page, { filename: file });
    }
    const Ind = page.SDInd as {
      build(e: object): { update(ctx: object): void; calibrate(dpr: number): void; node: Node };
      setPowerSaving(on: boolean): void;
    };
    const needle = Ind.build({
      id: "n",
      style: "needle",
      sensor: "gpu.temp",
      label: "GPU",
      unit: "",
      min: 0,
      max: 100,
    });
    needle.calibrate(1); // the tip is 78 px from the pivot: one degree is about 1.4 px
    const find = (n: Node): Node | undefined =>
      n.attrs?.["class"] === "nd" ? n : n.children?.map(find).find(Boolean);
    const set = (v: number) => needle.update({ v: { "gpu.temp": v }, max: {}, snap: false });
    set(50);
    transforms.length = 0;
    return { time, set, transforms, Ind, hand: () => find(needle.node)! };
  }

  it("animates a long move in CSS and writes a short one without a transition", () => {
    const h = load();
    h.set(80);
    expect(h.transforms).toHaveLength(1);
    expect(h.hand().style.transition ?? "").toBe("");
    h.time.advance(1000);
    h.set(81); // 2.7 degrees, under 4 px
    expect(h.hand().style.transition).toBe("none");
    h.time.advance(2000);
    expect(h.transforms).toHaveLength(1 + 4);
    expect(h.transforms.at(-1)).toBe("rotate(353.7deg)");
    expect(h.time.timers.size).toBe(0);
    h.set(20);
    expect(h.hand().style.transition).toBe("");
  });

  it("writes every move in at most ten steps while saving power", () => {
    const h = load();
    h.Ind.setPowerSaving(true);
    h.set(90);
    h.time.advance(1000);
    expect(h.transforms).toHaveLength(10);
  });

  it("does not write at all for less than a pixel", () => {
    const h = load();
    h.set(50.1);
    h.time.advance(1000);
    expect(h.transforms).toEqual([]);
  });
});
