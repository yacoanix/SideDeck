import { readFileSync } from "node:fs";
import vm from "node:vm";
import { describe, expect, it } from "vitest";

/* What the real panel.js shows and asks of the screen as the connection and the PC lock change. */

const read = (name: string) =>
  readFileSync(new URL(`../../../panel/${name}`, import.meta.url), "utf8");

const MINUTE = 60_000;

type Listener = () => void;

class FakeElement {
  children: FakeElement[] = [];
  listeners: Record<string, Listener[]> = {};
  style: Record<string, unknown> = { setProperty() {} };
  classList = { add() {}, remove() {}, toggle() {}, contains: () => false };
  className = "";
  textContent = "";
  hidden = false;
  clientWidth = 1000;
  addEventListener(type: string, listener: Listener) {
    (this.listeners[type] ??= []).push(listener);
  }
  emit(type: string) {
    for (const listener of this.listeners[type] ?? []) listener();
  }
  appendChild(child: FakeElement) {
    this.children.push(child);
    return child;
  }
  removeChild(child: FakeElement) {
    this.children.splice(this.children.indexOf(child), 1);
    return child;
  }
  setAttribute() {}
  querySelectorAll() {
    return [];
  }
  contains() {
    return false;
  }
}

interface Socket {
  onopen?: () => void;
  onmessage?: (e: { data: string }) => void;
  onclose?: (e: { code: number }) => void;
}

/** `missing` names bridge methods an older app does not have; `null` is a plain browser. */
function open(options: { missing?: string[]; language?: string; browser?: boolean } = {}) {
  const ids: Record<string, FakeElement> = {};
  const byId = (id: string) => (ids[id] ??= new FakeElement());
  const timers = new Map<number, { at: number; run: () => void }>();
  let nextTimer = 1;
  let now = 0;
  const sockets: Socket[] = [];
  const calls: [string, unknown][] = [];
  const locks = { held: 0 };
  const methods = ["setScreenOn", "setKeepAwake", "setBrightness", "setPcLocked"];
  const bridge: Record<string, unknown> = { getToken: () => "token" };
  for (const name of methods) {
    if (!options.missing?.includes(name)) {
      bridge[name] = (value: unknown) => calls.push([name, value]);
    }
  }
  const sandbox: Record<string, unknown> = {
    localStorage: { removeItem() {} },
    WebSocket: class {
      readyState = 1;
      constructor() {
        sockets.push(this as Socket);
      }
      send() {}
      close() {
        this.readyState = 3;
      }
    },
    SideDeck: bridge,
    location: { protocol: "https:", host: "localhost:47130" },
    navigator: {
      language: options.language ?? "en",
      wakeLock: {
        request: () => ({
          then(done: (lock: unknown) => void) {
            locks.held++;
            done({
              addEventListener() {},
              release: () => {
                locks.held--;
                return { catch() {} };
              },
            });
            return { catch() {} };
          },
        }),
      },
    },
    document: {
      getElementById: byId,
      querySelectorAll: () => [],
      createElement: () => new FakeElement(),
      addEventListener() {},
      documentElement: new FakeElement(),
      body: new FakeElement(),
      hidden: false,
    },
    setTimeout: (run: () => void, ms = 0) => {
      timers.set(nextTimer, { at: now + ms, run });
      return nextTimer++;
    },
    clearTimeout: (id: number) => timers.delete(id),
    addEventListener() {},
  };
  sandbox.window = sandbox;
  if (options.browser) sandbox.SideDeck = { getToken: () => "token" };
  for (const file of ["core.js", "faces.js", "indicators.js", "panel.js"]) {
    vm.runInNewContext(read(file), sandbox, { filename: file });
  }

  const socket = () => sockets[sockets.length - 1];
  const push = (message: unknown) => socket().onmessage?.({ data: JSON.stringify(message) });

  /** Runs the timers due within `ms`, in order. */
  function advance(ms: number) {
    const end = now + ms;
    for (;;) {
      const due = [...timers].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at);
      if (!due.length) break;
      const [id, timer] = due[0];
      timers.delete(id);
      now = timer.at;
      timer.run();
    }
    now = end;
  }
  const last = (...names: string[]) => [...calls].reverse().find(([n]) => names.includes(n));

  return {
    advance,
    push,
    calls,
    /** What the Android app calls around its own waiting. */
    app: () => sandbox.SideDeckPanel as { suspend(): void; resume(): void },
    locks,
    sockets,
    /** A new connection as the PC starts it: the lock state, then the layout. */
    connect(locked = false, extra: Record<string, unknown> = {}) {
      socket().onopen?.();
      push({ type: "power", screen: locked ? "off" : "on" });
      push({ type: "layout", theme: "dark", pages: [], ...extra });
    },
    drop: () => socket().onclose?.({ code: 1006 }),
    tap: () => byId("off").emit("click"),
    note: () => byId("note").textContent,
    screen: () => (!byId("app").hidden ? "panel" : byId("off").className || "message"),
    keep: () => last("setScreenOn", "setKeepAwake"),
    brightness: () => last("setBrightness")?.[1],
  };
}

describe("PC locked", () => {
  it("stays black when the lock state arrives before the layout", () => {
    const p = open();
    p.sockets[0].onopen?.();
    p.push({ type: "power", screen: "off" });
    expect(p.screen()).toBe("black");
    p.push({ type: "layout", theme: "dark", pages: [] });
    expect(p.screen()).toBe("black");
    expect(p.keep()).toEqual(["setScreenOn", false]);
    expect(p.locks.held).toBe(0);
    p.push({ type: "power", screen: "on" });
    expect(p.screen()).toBe("panel");
    expect(p.keep()).toEqual(["setScreenOn", true]);
  });
});

describe("no connection", () => {
  it("shows a permanent message, not a black screen, and keeps the screen on", () => {
    const p = open();
    expect(p.screen()).toBe("message");
    expect(p.note()).toBe("Connecting...");
    p.connect();
    p.drop();
    expect(p.screen()).toBe("message");
    expect(p.note()).toBe("No connection to the PC. Reconnecting...");
    expect(p.keep()).toEqual(["setScreenOn", true]);
    expect(p.locks.held).toBe(1);
    p.advance(9 * MINUTE);
    expect(p.note()).toBe("No connection to the PC. Reconnecting...");
    expect(p.keep()).toEqual(["setScreenOn", true]);
  });

  it("speaks Spanish", () => {
    const p = open({ language: "es-ES" });
    p.connect();
    p.drop();
    expect(p.note()).toBe("Sin conexi\u00f3n con el PC. Reconectando...");
  });

  it("stops keeping the screen on after ten minutes, without dimming, despite the retries", () => {
    const p = open();
    p.connect();
    p.drop();
    for (let i = 0; i < 10; i++) {
      p.advance(MINUTE); // the retry opens a new socket, which fails too
      p.drop();
    }
    p.advance(1000);
    expect(p.sockets.length).toBeGreaterThan(5);
    expect(p.keep()).toEqual(["setKeepAwake", false]);
    expect(p.locks.held).toBe(0);
    expect(p.screen()).toBe("message");
    p.drop(); // a further failed attempt keeps it that way
    p.advance(MINUTE);
    expect(p.keep()).toEqual(["setKeepAwake", false]);
  });

  it("starts the ten minutes again on a tap", () => {
    const p = open();
    p.connect();
    p.drop();
    p.advance(11 * MINUTE);
    p.tap();
    expect(p.keep()).toEqual(["setScreenOn", true]);
    expect(p.locks.held).toBe(1);
    p.advance(9 * MINUTE);
    expect(p.keep()).toEqual(["setScreenOn", true]);
    p.advance(2 * MINUTE);
    expect(p.keep()).toEqual(["setKeepAwake", false]);
  });

  it("returns to normal on reconnection and counts afresh next time", () => {
    const p = open();
    p.connect();
    p.drop();
    p.advance(11 * MINUTE);
    p.connect();
    expect(p.screen()).toBe("panel");
    expect(p.keep()).toEqual(["setScreenOn", true]);
    p.advance(20 * MINUTE);
    expect(p.keep()).toEqual(["setScreenOn", true]);
    p.drop();
    p.advance(9 * MINUTE);
    expect(p.keep()).toEqual(["setScreenOn", true]);
  });

  it("falls back to setScreenOn on an app without setKeepAwake", () => {
    const p = open({ missing: ["setKeepAwake", "setBrightness"] });
    p.connect(false, { brightness: 50 });
    p.drop();
    p.advance(11 * MINUTE);
    expect(p.keep()).toEqual(["setScreenOn", false]);
    p.connect();
    expect(p.keep()).toEqual(["setScreenOn", true]);
  });
});

describe("PC locked", () => {
  it("goes black and dims until it is unlocked; a tap does nothing", () => {
    const p = open();
    p.connect();
    p.push({ type: "power", screen: "off" });
    expect(p.screen()).toBe("black");
    expect(p.note()).toBe("");
    expect(p.keep()).toEqual(["setScreenOn", false]);
    p.tap();
    expect(p.screen()).toBe("black");
    p.push({ type: "power", screen: "on" });
    expect(p.screen()).toBe("panel");
    expect(p.keep()).toEqual(["setScreenOn", true]);
  });

  it("stays black if the connection is then lost, until a tap shows the message", () => {
    const p = open();
    p.connect(true);
    p.drop();
    p.advance(MINUTE);
    expect(p.screen()).toBe("black");
    expect(p.keep()).toEqual(["setScreenOn", false]);
    p.tap();
    expect(p.screen()).toBe("message");
    expect(p.note()).toBe("No connection to the PC. Reconnecting...");
    expect(p.keep()).toEqual(["setScreenOn", true]);
  });

  it("is never left black after reconnecting to an unlocked PC", () => {
    const p = open();
    p.connect(true);
    p.drop();
    p.advance(30 * MINUTE);
    p.connect(false);
    expect(p.screen()).toBe("panel");
    expect(p.keep()).toEqual(["setScreenOn", true]);
  });

  it("stays black through a reconnection while still locked", () => {
    const p = open();
    p.connect(true);
    p.drop();
    p.advance(MINUTE);
    p.connect(true);
    expect(p.screen()).toBe("black");
    expect(p.keep()).toEqual(["setScreenOn", false]);
  });
});

describe("brightness", () => {
  it("hands the PC's level to the app, live, and -1 for the device's own", () => {
    const p = open();
    p.connect(false, { brightness: 55 });
    expect(p.brightness()).toBe(55);
    p.push({ type: "layout", theme: "dark", pages: [], brightness: 80 });
    expect(p.brightness()).toBe(80);
    p.push({ type: "layout", theme: "dark", pages: [], brightness: null });
    expect(p.brightness()).toBe(-1);
  });

  it("clamps what it passes on", () => {
    const p = open();
    p.connect(false, { brightness: 1 });
    expect(p.brightness()).toBe(10);
    p.push({ type: "layout", theme: "dark", pages: [], brightness: "90" });
    expect(p.brightness()).toBe(-1);
  });

  it("does nothing without the bridge method", () => {
    const p = open({ browser: true });
    expect(() => p.connect(false, { brightness: 40 })).not.toThrow();
    expect(p.screen()).toBe("panel");
  });
});

describe("the Android app waiting with the screen off", () => {
  it("is told the lock state the PC reported", () => {
    const p = open();
    p.connect(true);
    p.push({ type: "power", screen: "on" });
    expect(p.calls.filter(([name]) => name === "setPcLocked").map(([, v]) => v)).toEqual([
      true,
      false,
    ]);
  });

  it("drops the connection without reconnecting and keeps what is shown", () => {
    const p = open();
    p.connect();
    p.app().suspend();
    p.sockets[0].onclose?.({ code: 1005 });
    p.advance(10 * MINUTE);
    expect(p.sockets).toHaveLength(1);
    expect(p.screen()).toBe("panel");

    p.app().resume();
    expect(p.sockets).toHaveLength(2);
    expect(p.screen()).toBe("panel");
    p.connect();
    expect(p.screen()).toBe("panel");
  });

  it("does nothing on a resume that was not suspended", () => {
    const p = open();
    p.connect();
    p.app().resume();
    expect(p.sockets).toHaveLength(1);
  });
});
