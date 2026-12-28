import { readFileSync } from "node:fs";
import vm from "node:vm";
import { describe, expect, it } from "vitest";

/* What the real panel.js keeps when the PC sends a new layout, as it does after every edit. */

const read = (name: string) =>
  readFileSync(new URL(`../../../panel/${name}`, import.meta.url), "utf8");

type Listener = (event: Record<string, unknown>) => void;

class FakeElement {
  children: FakeElement[] = [];
  listeners: Record<string, Listener[]> = {};
  attributes: Record<string, string> = {};
  style: Record<string, unknown> = { setProperty() {} };
  classes = new Set<string>();
  classList = {
    add: (...names: string[]) => names.forEach((n) => this.classes.add(n)),
    remove: (...names: string[]) => names.forEach((n) => this.classes.delete(n)),
    toggle() {},
    contains: (name: string) => this.classes.has(name),
  };
  className = "";
  textContent = "";
  nodeValue = "";
  hidden = false;
  clientWidth = 1000;
  clientHeight = 600;
  addEventListener(type: string, listener: Listener) {
    (this.listeners[type] ??= []).push(listener);
  }
  emit(type: string, event: Record<string, unknown> = {}) {
    for (const listener of this.listeners[type] ?? []) listener(event);
  }
  appendChild(child: FakeElement) {
    this.children.push(child);
    return child;
  }
  removeChild(child: FakeElement) {
    this.children.splice(this.children.indexOf(child), 1);
    return child;
  }
  setAttribute(name: string, value: string) {
    this.attributes[name] = value;
  }
  getBoundingClientRect() {
    return { width: 100, height: 100 };
  }
  querySelectorAll() {
    return [];
  }
  contains() {
    return false;
  }
  /** Every element below this one. */
  all(): FakeElement[] {
    return this.children.flatMap((c) => [c, ...c.all()]);
  }
}

const graph = (id: string, sensor: string) => ({
  id,
  style: "graph",
  sensor,
  x: 0,
  y: 0,
  w: 2,
  h: 1,
  label: id,
  unit: "%",
  min: 0,
  max: 100,
});

function layout(label: string, sensor = "cpu.load", offLabel = "Off") {
  return {
    type: "layout",
    theme: "dark",
    pages: [
      {
        id: "deck",
        name: label,
        columns: 3,
        rows: 2,
        indicators: [graph("g", sensor)],
        buttons: [
          { id: "off", label: offLabel, confirm: true, x: 0, y: 1, w: 1, h: 1 },
          { id: "plain", label: "Plain", x: 1, y: 1, w: 1, h: 1 },
        ],
      },
    ],
  };
}

function open() {
  const ids: Record<string, FakeElement> = {};
  const byId = (id: string) => (ids[id] ??= new FakeElement());
  const sent: string[] = [];
  const timers = new Map<number, { at: number; run: () => void }>();
  const onDocument = new FakeElement();
  let nextTimer = 1;
  let now = 0;
  let socket: { onopen?: () => void; onmessage?: (e: { data: string }) => void } = {};
  const sandbox: Record<string, unknown> = {
    localStorage: { removeItem() {} },
    WebSocket: class {
      readyState = 1;
      constructor() {
        socket = this as typeof socket;
      }
      send(data: string) {
        sent.push(data);
      }
      close() {
        this.readyState = 3;
      }
    },
    SideDeck: { getToken: () => "token" },
    location: { protocol: "https:", host: "localhost:47130" },
    navigator: { language: "en" },
    performance: { now: () => now },
    requestAnimationFrame: () => 0,
    document: {
      getElementById: byId,
      querySelectorAll: () => [],
      createElement: () => new FakeElement(),
      createElementNS: () => new FakeElement(),
      createTextNode: () => new FakeElement(),
      addEventListener: (type: string, listener: Listener) =>
        onDocument.addEventListener(type, listener),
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
  for (const file of ["core.js", "faces.js", "indicators.js", "panel.js"]) {
    vm.runInNewContext(read(file), sandbox, { filename: file });
  }
  const push = (message: unknown) => socket.onmessage?.({ data: JSON.stringify(message) });
  socket.onopen?.();
  push(layout("one"));

  const view = byId("view");
  const page = () => byId("track").children[0];
  const keys = () =>
    page()
      .all()
      .filter((e) => e.className === "key");
  const line = () =>
    page()
      .all()
      .find((e) => e.attributes.class === "ln");
  /** How many readings the graph's line draws. */
  const points = () => line()?.attributes.d?.match(/[ML]/g)?.length ?? 0;
  const reading = () => push({ type: "sensors", data: { cpu: { load: 40 } } });
  const name = () => byId("nav").children[0].textContent;

  function advance(ms: number) {
    now += ms;
    for (const [id, timer] of [...timers]) {
      if (timer.at <= now) {
        timers.delete(id);
        timer.run();
      }
    }
  }
  const at = (x: number) => ({ touches: [{ clientX: x, clientY: 100 }], timeStamp: now });
  const down = (x = 500) => {
    onDocument.emit("touchstart", at(x));
    view.emit("touchstart", at(x));
  };
  const move = (x: number) =>
    view.emit("touchmove", { ...at(x), cancelable: true, preventDefault() {} });
  const up = () => {
    view.emit("touchend", { timeStamp: now });
    onDocument.emit("touchend", { touches: [], timeStamp: now });
  };
  const tap = (n: number) => {
    down();
    const key = keys()[n];
    up();
    key.emit("click", { timeStamp: now });
    advance(400);
  };
  const presses = () => sent.filter((s) => s.includes('"press"')).length;
  /** The Android app taking over the connection with its screen off, and giving it back. */
  const app = () => sandbox.SideDeckPanel as { suspend(): void; resume(): void };
  const reconnect = () => {
    app().suspend();
    app().resume();
    socket.onopen?.();
  };
  return { push, reading, points, name, keys, tap, down, move, up, advance, presses, reconnect };
}

describe("a new layout", () => {
  it("keeps the history of the graphs that are still there", () => {
    const panel = open();
    for (let i = 0; i < 5; i++) panel.reading();
    expect(panel.points()).toBe(5);
    panel.push(layout("two"));
    expect(panel.name()).toBe("two");
    panel.reading();
    expect(panel.points()).toBe(6);
  });

  it("starts the history again when the graph shows something else", () => {
    const panel = open();
    for (let i = 0; i < 5; i++) panel.reading();
    panel.push(layout("two", "gpu.load"));
    panel.reading();
    expect(panel.points()).toBe(1);
  });

  it("waits for the finger to leave the screen", () => {
    const panel = open();
    panel.down();
    panel.move(400);
    panel.push(layout("two"));
    panel.push(layout("three"));
    expect(panel.name()).toBe("one");
    panel.up();
    panel.advance(400);
    expect(panel.name()).toBe("three");
  });

  it("keeps the same button armed", () => {
    const panel = open();
    panel.tap(0);
    panel.push(layout("two"));
    expect(panel.keys()[0].classes.has("armed")).toBe(true);
    panel.advance(200);
    panel.tap(0);
    expect(panel.presses()).toBe(1);
  });

  it("disarms a button that changed, and ignores the tap already on its way", () => {
    const panel = open();
    panel.tap(0);
    panel.push(layout("one", "cpu.load", "Other"));
    expect(panel.keys().some((k) => k.classes.has("armed"))).toBe(false);
    panel.tap(1);
    expect(panel.presses()).toBe(0);
    panel.advance(1000);
    panel.tap(1);
    expect(panel.presses()).toBe(1);
  });
});

describe("a connection given back by the Android app", () => {
  it("keeps the graph history, with the same layout or one edited meanwhile", () => {
    const panel = open();
    for (let i = 0; i < 5; i++) panel.reading();
    panel.reconnect();
    panel.push(layout("one"));
    panel.reading();
    expect(panel.points()).toBe(6);
    panel.reconnect();
    panel.push(layout("two"));
    expect(panel.name()).toBe("two");
    panel.reading();
    expect(panel.points()).toBe(7);
  });

  it("applies a layout that was held back by a finger before the screen went off", () => {
    const panel = open();
    panel.down();
    panel.move(400);
    panel.push(layout("two"));
    panel.reconnect();
    panel.push(layout("three"));
    panel.up();
    panel.advance(400);
    expect(panel.name()).toBe("three");
  });
});
