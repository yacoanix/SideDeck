import { readFileSync } from "node:fs";
import vm from "node:vm";
import { describe, expect, it } from "vitest";

const read = (name: string) =>
  readFileSync(new URL(`../../../panel/${name}`, import.meta.url), "utf8");

/** A stand-in for any DOM object: every property is another stand-in, every call returns one. */
function dummy(): unknown {
  const target = function () {};
  const proxy: unknown = new Proxy(target, {
    get: (_t, prop) => (prop === Symbol.toPrimitive ? () => 0 : proxy),
    set: () => true,
    apply: () => proxy,
  });
  return proxy;
}

interface Run {
  storage: { calls: string[]; removed: string[] };
  sockets: { url: string; sent: string[] }[];
  status: string;
}

/** Runs panel.js against stubs; `bridge` is `window.SideDeck` (absent in a plain browser). */
function run(bridge?: { getToken: () => string }): Run {
  const out: Run = { storage: { calls: [], removed: [] }, sockets: [], status: "" };
  const localStorage = {
    getItem: (k: string) => (out.storage.calls.push(`get ${k}`), null),
    setItem: (k: string) => out.storage.calls.push(`set ${k}`),
    removeItem: (k: string) => out.storage.removed.push(k),
  };
  class FakeSocket {
    sent: string[] = [];
    onopen: (() => void) | null = null;
    constructor(public url: string) {
      out.sockets.push(this);
    }
    send(data: string) {
      this.sent.push(data);
    }
    close() {}
  }
  const timers: unknown[] = [];
  const sandbox: Record<string, unknown> = {
    localStorage,
    WebSocket: FakeSocket,
    XMLHttpRequest: class {
      constructor() {
        out.storage.calls.push("xhr");
      }
    },
    location: { protocol: "https:", host: "localhost:47130" },
    navigator: { language: "en" },
    document: {
      getElementById: dummy,
      querySelector: dummy,
      querySelectorAll: () => [],
      createElement: dummy,
      addEventListener: () => {},
      documentElement: dummy(),
      body: dummy(),
      hidden: false,
    },
    setTimeout: (f: unknown) => timers.push(f),
    clearTimeout: () => {},
    setInterval: () => 0,
    clearInterval: () => {},
    requestAnimationFrame: () => 0,
    performance: { now: () => 0 },
    addEventListener: () => {},
    console,
  };
  if (bridge) sandbox.SideDeck = bridge;
  sandbox.window = sandbox;
  // The panel is plain scripts sharing `window`, loaded in the order of index.html.
  for (const file of ["core.js", "faces.js", "indicators.js", "panel.js"]) {
    vm.runInNewContext(read(file), sandbox, { filename: file });
  }
  return out;
}

describe("panel token handling", () => {
  it("never reads or writes the token in localStorage", () => {
    const source = read("panel.js");
    const uses = [...source.matchAll(/localStorage\s*\.\s*(\w+)/g)].map((m) => m[1]);
    // The only allowed use is deleting a token that an older version left behind.
    expect(uses).toEqual(["removeItem"]);
    expect(source).not.toMatch(/sessionStorage|indexedDB|document\.cookie/);
  });

  it("has no pairing form or pairing request: pairing is native", () => {
    expect(read("panel.js")).not.toMatch(/api\/pair|XMLHttpRequest|fetch\(/);
    expect(read("index.html")).not.toMatch(/<form|<input/i);
  });

  it("uses the token the app hands over and keeps it out of storage", () => {
    const out = run({ getToken: () => "secret-token" });
    expect(out.storage.calls).toEqual([]);
    expect(out.storage.removed).toEqual(["sidedeck.token"]);
    expect(out.sockets).toHaveLength(1);
    expect(out.sockets[0].url).toBe("wss://localhost:47130/ws");
  });

  it("does not connect without the bridge, even if storage holds a token", () => {
    const out = run();
    expect(out.sockets).toHaveLength(0);
    expect(out.storage.calls).toEqual([]);
  });

  it("does not connect when the bridge withholds the token (unpinned origin)", () => {
    const out = run({ getToken: () => "" });
    expect(out.sockets).toHaveLength(0);
  });
});

describe("panel page navigation", () => {
  it("opens top-level pages through the id-to-screen map, not the list position", () => {
    const source = read("panel.js");
    expect(source).not.toMatch(/go\(top \+ 1/);
    // Every top-level page (indicator pages included) is a screen of its own.
    expect(source).toMatch(/topDom\[page\.id\] = pages\.length/);
    expect(source).not.toMatch(/topDom\[page\.id\] = 0/);
  });
});

describe("panel reload on update", () => {
  it("reloads when a later layout comes from a different build", () => {
    const source = read("panel.js");
    expect(source).toMatch(/loadedBuild !== layout\.build/);
    expect(source).toMatch(/location\.reload\(\)/);
    expect(source).toMatch(/SDInd\.setAnimation\(layout\.animation\)/);
  });
});

describe("indicators are display-only", () => {
  it("never send anything, store anything or reach the network", () => {
    for (const file of ["core.js", "faces.js", "indicators.js"]) {
      const source = read(file);
      expect(source, file).not.toMatch(
        /WebSocket|\.send\(|fetch\(|XMLHttpRequest|localStorage|sessionStorage|addEventListener\(\s*["'](click|touch)/,
      );
    }
  });

  it("only sends the press of a button id", () => {
    const sends = [...read("panel.js").matchAll(/\.send\(([^;]*)\)/g)].map((m) => m[1]);
    expect(sends).toHaveLength(2);
    expect(sends.some((s) => s.includes('"hello"'))).toBe(true);
    expect(sends.some((s) => s.includes('type: "press", id: id'))).toBe(true);
  });
});

describe("panel robustness", () => {
  const source = read("panel.js");
  it("keeps page ids from touching the prototype and feeds folder sparklines", () => {
    expect(source).toMatch(/topDom = Object\.create\(null\)/);
    expect(source).toMatch(/folderInds\[f\]\.push\(ctx\)/);
    expect(source).toMatch(/delete keyEls\[id\]/);
  });
});

/** A DOM just big enough for indicators.js: nodes that record attributes and children. */
function fakeDom() {
  const mk = (): Record<string, unknown> => {
    const node: Record<string, unknown> = {
      children: [] as unknown[],
      attrs: {} as Record<string, string>,
      writes: 0,
      style: { setProperty() {} },
      classList: { toggle() {}, add() {}, remove() {} },
      appendChild(c: unknown) {
        (node.children as unknown[]).push(c);
        return c;
      },
      setAttribute(k: string, v: string) {
        (node.attrs as Record<string, string>)[k] = v;
        node.writes = (node.writes as number) + 1;
      },
      getAttribute(k: string) {
        return (node.attrs as Record<string, string>)[k] ?? null;
      },
    };
    return node;
  };
  return {
    createElement: mk,
    createElementNS: () => mk(),
    createTextNode: (t: string) => ({ nodeValue: t }),
    documentElement: mk(),
  };
}

function loadIndicators() {
  const sandbox: Record<string, unknown> = {
    document: fakeDom(),
    requestAnimationFrame: () => 0,
    performance: { now: () => 0 },
  };
  sandbox.window = sandbox;
  for (const file of ["core.js", "faces.js", "indicators.js"]) {
    vm.runInNewContext(read(file), sandbox, { filename: file });
  }
  return sandbox.SDInd as {
    build(
      e: Record<string, unknown>,
      theme?: string,
    ): {
      node: { children: unknown[]; className: string };
      update(ctx: unknown): void;
      push?(ctx: unknown): void;
    };
  };
}

const base = { id: "i", x: 0, y: 0, w: 2, h: 2, label: "L", unit: "", sensor: "gpu.temp" };

describe("indicator building", () => {
  it("draws a bounded number of dial ticks even for a huge range", () => {
    const ind = loadIndicators();
    const count = (n: unknown): number =>
      1 +
      ((n as { children?: unknown[] }).children ?? []).reduce((a: number, c) => a + count(c), 0);
    const huge = ind.build({ ...base, style: "needle", min: 1e16, max: 1e16 + 4 });
    expect(count(huge.node)).toBeLessThan(300);
  });

  it("builds a secondary value for an unknown sensor id without throwing", () => {
    const ind = loadIndicators();
    expect(() =>
      ind.build({ ...base, style: "number", min: 0, max: 100, secondary: "nope.sensor" }),
    ).not.toThrow();
  });

  it("rewrites a sparkline only when its path changed", () => {
    const ind = loadIndicators();
    const g = ind.build({ ...base, style: "graph", min: 0, max: 100 });
    const ctx = { v: { "gpu.temp": 50 }, max: {}, snap: false };
    g.push?.(ctx);
    g.update(ctx);
    const path = (g.node.children as { children: Record<string, unknown>[] }[])[1].children[1];
    const writes = path.writes as number;
    g.update(ctx);
    expect(path.writes).toBe(writes);
    g.push?.({ ...ctx, v: { "gpu.temp": 80 } });
    g.update(ctx);
    expect(path.writes).toBe(writes + 1);
  });
});

describe("tube themes", () => {
  interface Node {
    className?: string;
    attrs?: Record<string, string>;
    style?: Record<string, string>;
    children?: Node[];
  }
  const all = (n: Node): Node[] => [n, ...(n.children ?? []).flatMap(all)];
  const styles = ["needle", "ring", "leds", "number", "text", "bar", "graph", "cores", "limits"];
  const reading = (value: unknown) => ({ v: { "gpu.temp": value }, max: {}, snap: true });

  it("build every indicator style and take missing data", () => {
    const ind = loadIndicators();
    for (const theme of ["scope", "crt"]) {
      for (const style of styles) {
        const made = ind.build({ ...base, style, min: -20, max: 4000, redFrom: 3000 }, theme);
        for (const value of [50, null, 3500]) {
          made.push?.(reading(value));
          expect(() => made.update(reading(value)), theme + style).not.toThrow();
        }
      }
    }
  });

  it("draw the figure of a dial as strokes and mark it past the red line", () => {
    const ind = loadIndicators();
    for (const theme of ["scope", "crt"]) {
      const made = ind.build({ ...base, style: "needle", min: 0, max: 100, redFrom: 85 }, theme);
      made.update(reading(90));
      const figure = all(made.node as Node).find((n) => n.attrs?.class === "vf dv hot");
      expect(figure, theme).toBeDefined();
      const paths = all(figure as Node).filter((n) => n.attrs?.d);
      expect(paths.map((p) => p.attrs?.class)).toEqual(["glow", "core"]);
    }
  });

  it("slide a bar in on the oscilloscope and stretch it elsewhere", () => {
    const ind = loadIndicators();
    const fill = (theme: string) => {
      const made = ind.build({ ...base, style: "bar", min: 0, max: 100 }, theme);
      made.update(reading(25));
      return all(made.node as Node).find((n) => n.style?.transform)?.style?.transform;
    };
    expect(fill("scope")).toBe("translateX(-75.0%)");
    expect(fill("crt")).toBe("scaleX(0.250)");
    expect(fill("sport")).toBe("scaleX(0.250)");
  });

  it("colour by channel, and leave the other themes as they were", () => {
    const ind = loadIndicators();
    const cls = (sensor: string, theme: string) =>
      ind.build({ ...base, style: "graph", sensor, min: 0, max: 100 }, theme).node.className;
    expect(cls("cpu.temp", "scope")).toBe("el graph t g-cpu");
    expect(cls("gpu.vram", "crt")).toBe("el graph t g-vram");
    expect(cls("sys.nd", "crt")).toBe("el graph t g-sys");
    expect(cls("cpu.temp", "sport")).toBe("el graph t");
    expect(cls("cpu.temp", "dark")).toBe("el graph");
  });
});

describe("button images", () => {
  const source = read("panel.js");
  it("validates what the PC pushes and never asks for anything", () => {
    expect(source).toMatch(/C\.imageUri\(msg\.data\)/);
    expect(source).toMatch(/!uri \|\| !C\.isImageId\(msg\.id\)/);
    expect(source).not.toMatch(/type: "image"|getImage/);
  });
});
