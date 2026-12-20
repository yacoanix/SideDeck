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
  // The panel is three plain scripts sharing `window`, loaded in the order of index.html.
  for (const file of ["core.js", "indicators.js", "panel.js"]) {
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
    for (const file of ["core.js", "indicators.js"]) {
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
