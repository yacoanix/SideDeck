import { readFileSync } from "node:fs";
import vm from "node:vm";
import { describe, expect, it } from "vitest";

/* The real panel.js while a page moves: sensor readings are kept but not drawn until the drag and
 * the slide are over, and the Android app is told to draw at full rate meanwhile. */

const read = (name: string) =>
  readFileSync(new URL(`../../../panel/${name}`, import.meta.url), "utf8");

type Listener = (event: Record<string, unknown>) => void;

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
  setAttribute() {}
  querySelectorAll() {
    return [];
  }
  contains() {
    return false;
  }
}

function open({ olderApp = false } = {}) {
  const ids: Record<string, FakeElement> = {};
  const byId = (id: string) => (ids[id] ??= new FakeElement());
  const doc = new FakeElement();
  const document = {
    getElementById: byId,
    querySelectorAll: () => [],
    createElement: () => new FakeElement(),
    addEventListener: doc.addEventListener.bind(doc),
    documentElement: new FakeElement(),
    body: new FakeElement(),
    hidden: false,
    visibilityState: "visible",
  };
  const timers = new Map<number, { run: () => void; ms: number }>();
  let nextTimer = 1;
  const motion: boolean[] = [];
  let socket: { onopen?: () => void; onmessage?: (e: { data: string }) => void } = {};
  const app: Record<string, unknown> = { getToken: () => "token" };
  if (!olderApp) app.setSmoothMotion = (on: boolean) => motion.push(on);
  const sandbox: Record<string, unknown> = {
    localStorage: { removeItem() {} },
    WebSocket: class {
      readyState = 1;
      constructor() {
        socket = this as typeof socket;
      }
      send() {}
    },
    SideDeck: app,
    location: { protocol: "https:", host: "localhost:47130" },
    navigator: { language: "en" },
    document,
    setTimeout: (run: () => void, ms: number) => {
      timers.set(nextTimer, { run, ms });
      return nextTimer++;
    },
    clearTimeout: (id: number) => timers.delete(id),
    addEventListener() {},
  };
  sandbox.window = sandbox;
  for (const file of ["core.js", "faces.js", "indicators.js"]) {
    vm.runInNewContext(read(file), sandbox, { filename: file });
  }
  // Indicators that only record what they are given.
  const drawn: number[] = [];
  const history: number[] = [];
  const load = (ctx: { v: Record<string, number> }) => ctx.v["cpu.load"]!;
  (sandbox.SDInd as { build: () => unknown }).build = () => ({
    node: new FakeElement(),
    push: (ctx: { v: Record<string, number> }) => history.push(load(ctx)),
    update: (ctx: { v: Record<string, number> }) => drawn.push(load(ctx)),
  });
  (sandbox.SDCore as Record<string, unknown>).resolve = (data: { load: number }) => ({
    v: { "cpu.load": data.load },
    max: {},
  });
  (sandbox.SDCore as Record<string, unknown>).makeSmoother = () => (v: unknown) => v;
  vm.runInNewContext(read("panel.js"), sandbox, { filename: "panel.js" });

  const send = (msg: unknown) => socket.onmessage?.({ data: JSON.stringify(msg) });
  socket.onopen?.();
  const page = (id: string) => ({ id, columns: 1, rows: 1, buttons: [], indicators: [{}] });
  send({ type: "layout", theme: "dark", pages: [page("one"), page("two")] });

  const view = byId("view");
  const track = byId("track");
  const at = (x: number) => ({ touches: [{ clientX: x, clientY: 100 }], timeStamp: 0 });
  const move = (x: number) =>
    view.emit("touchmove", { ...at(x), cancelable: true, preventDefault() {} });

  return {
    drawn,
    history,
    motion,
    track,
    sensors: (value: number) => send({ type: "sensors", data: { load: value } }),
    startDrag: () => {
      view.emit("touchstart", at(800));
      move(500);
    },
    lift: (type = "touchend") => view.emit(type, { timeStamp: 1000 }),
    secondFinger: () => view.emit("touchstart", { touches: [{}, {}], timeStamp: 0 }),
    slideEnds: () => track.emit("transitionend", { target: track }),
    autoPage: () => send({ type: "autoPage", id: "two" }),
    runTimers: (ms: number) => {
      for (const [id, timer] of [...timers]) {
        if (timer.ms !== ms) continue;
        timers.delete(id);
        timer.run();
      }
    },
    hide: () => {
      document.hidden = true;
      document.visibilityState = "hidden";
      doc.emit("visibilitychange");
    },
  };
}

const SLIDE_FALLBACK_MS = 300;

describe("panel while a page moves", () => {
  it("holds readings through the drag and the slide, then draws only the latest", () => {
    const panel = open();
    panel.sensors(1);
    panel.startDrag();
    panel.drawn.length = 0;
    panel.sensors(2);
    panel.sensors(3);
    expect(panel.drawn).toEqual([]);
    panel.lift();
    panel.drawn.length = 0; // the incoming page's first draw, before it slides
    panel.sensors(4);
    expect(panel.drawn).toEqual([]);
    panel.slideEnds();
    expect(panel.drawn).toEqual([4]);
  });

  it("keeps every sample in the graphs' history", () => {
    const panel = open();
    panel.startDrag();
    panel.sensors(1);
    panel.sensors(2);
    // Both pages keep a history, hidden or not.
    expect(panel.history).toEqual([1, 1, 2, 2]);
  });

  it("draws after a cancelled drag", () => {
    const panel = open();
    panel.startDrag();
    panel.sensors(5);
    panel.lift("touchcancel");
    panel.slideEnds();
    expect(panel.drawn.at(-1)).toBe(5);
  });

  it("draws when a second finger abandons the drag", () => {
    const panel = open();
    panel.startDrag();
    panel.sensors(5);
    panel.secondFinger();
    expect(panel.drawn.at(-1)).toBe(5);
  });

  it("ends a slide that sends no transitionend", () => {
    const panel = open();
    panel.autoPage();
    panel.drawn.length = 0;
    panel.sensors(6);
    expect(panel.drawn).toEqual([]);
    panel.runTimers(SLIDE_FALLBACK_MS);
    expect(panel.drawn).toEqual([6]);
    expect(panel.motion).toEqual([true, false]);
  });

  it("ignores the transitions of what is inside the track", () => {
    const panel = open();
    panel.autoPage();
    panel.track.emit("transitionend", { target: new FakeElement() });
    expect(panel.motion).toEqual([true]);
    panel.slideEnds();
    expect(panel.motion).toEqual([true, false]);
  });

  it("ends the slide when the page is hidden", () => {
    const panel = open();
    panel.autoPage();
    panel.hide();
    expect(panel.motion).toEqual([true, false]);
  });

  it("works with an app that cannot lift the frame-rate cap", () => {
    const panel = open({ olderApp: true });
    panel.autoPage();
    panel.sensors(7);
    panel.slideEnds();
    expect(panel.drawn.at(-1)).toBe(7);
  });
});
