import { readFileSync } from "node:fs";
import vm from "node:vm";
import { describe, expect, it } from "vitest";

/* The two-tap confirmation of the real panel.js. */

const read = (name: string) =>
  readFileSync(new URL(`../../../panel/${name}`, import.meta.url), "utf8");

type Listener = (event: Record<string, unknown>) => void;

class FakeElement {
  children: FakeElement[] = [];
  listeners: Record<string, Listener[]> = {};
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

function open(language = "en") {
  const ids: Record<string, FakeElement> = {};
  const byId = (id: string) => (ids[id] ??= new FakeElement());
  const sent: string[] = [];
  const timers = new Map<number, { at: number; run: () => void }>();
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
    },
    SideDeck: { getToken: () => "token" },
    location: { protocol: "https:", host: "localhost:47130" },
    navigator: { language },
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
  for (const file of ["core.js", "faces.js", "indicators.js", "panel.js"]) {
    vm.runInNewContext(read(file), sandbox, { filename: file });
  }
  const layout = {
    type: "layout",
    theme: "dark",
    pages: [
      {
        id: "deck",
        columns: 3,
        rows: 1,
        buttons: [
          { id: "off", label: "Off", confirm: true },
          { id: "also", label: "Also", confirm: true },
          { id: "plain", label: "Plain" },
        ],
      },
      { id: "other", columns: 1, rows: 1, buttons: [{ id: "elsewhere", label: "Else" }] },
    ],
  };
  const push = (message: unknown) => socket.onmessage?.({ data: JSON.stringify(message) });
  socket.onopen?.();
  push(layout);

  const view = byId("view");
  const key = (n: number) => byId("track").children[0].children[n];
  const label = (n: number) => key(n).children[0].textContent;
  const armed = (n: number) => key(n).classes.has("armed");

  function advance(ms: number) {
    now += ms;
    for (const [id, timer] of [...timers]) {
      if (timer.at <= now) {
        timers.delete(id);
        timer.run();
      }
    }
  }
  function tap(n: number) {
    view.emit("touchstart", { touches: [{ clientX: 500, clientY: 100 }], timeStamp: now });
    view.emit("touchend", { timeStamp: now });
    key(n).emit("click", { timeStamp: now });
  }
  function swipe(from: number, to: number) {
    view.emit("touchstart", { touches: [{ clientX: from, clientY: 100 }], timeStamp: now });
    view.emit("touchmove", {
      touches: [{ clientX: to, clientY: 100 }],
      timeStamp: now,
      cancelable: true,
      preventDefault() {},
    });
    view.emit("touchend", { timeStamp: now });
  }
  const presses = () =>
    sent.filter((s) => s.includes('"press"')).map((s) => (JSON.parse(s) as { id: string }).id);
  /** A tap on the first button of the second page. */
  function tapOther() {
    byId("track").children[1].children[0].emit("click", { timeStamp: now });
  }
  return { tap, tapOther, swipe, advance, armed, label, presses, push, key, layout };
}

describe("panel press confirmation", () => {
  it("arms on the first tap and sends on the second", () => {
    const panel = open();
    panel.tap(0);
    expect(panel.presses()).toEqual([]);
    expect(panel.armed(0)).toBe(true);
    expect(panel.label(0)).toBe("Tap again");
    panel.advance(2900);
    panel.tap(0);
    expect(panel.presses()).toEqual(["off"]);
    expect(panel.armed(0)).toBe(false);
    expect(panel.label(0)).toBe("Off");
  });

  it("disarms after three seconds", () => {
    const panel = open();
    panel.tap(0);
    panel.advance(3000);
    expect(panel.armed(0)).toBe(false);
    expect(panel.label(0)).toBe("Off");
    panel.tap(0);
    expect(panel.presses()).toEqual([]);
  });

  it("keeps only one button armed and leaves plain buttons alone", () => {
    const panel = open();
    panel.tap(0);
    panel.tap(1);
    expect([panel.armed(0), panel.armed(1)]).toEqual([false, true]);
    panel.tap(2);
    expect(panel.armed(1)).toBe(false);
    expect(panel.presses()).toEqual(["plain"]);
    panel.tap(0);
    expect(panel.presses()).toEqual(["plain"]);
  });

  it("disarms on a swipe, and the swipe's own click neither sends nor arms", () => {
    const panel = open();
    panel.tap(0);
    panel.swipe(500, 560);
    panel.key(0).emit("click", { timeStamp: 0 });
    expect(panel.armed(0)).toBe(false);
    expect(panel.presses()).toEqual([]);
    // The next gesture counts again, from the start.
    panel.tap(0);
    expect(panel.armed(0)).toBe(true);
    panel.advance(600);
    panel.tap(0);
    expect(panel.presses()).toEqual(["off"]);
  });

  it("ignores an accidental double tap and stays armed", () => {
    const panel = open();
    panel.tap(0);
    panel.advance(100);
    panel.tap(0);
    expect(panel.presses()).toEqual([]);
    expect(panel.armed(0)).toBe(true);
    expect(panel.label(0)).toBe("Tap again");
    panel.advance(600);
    panel.tap(0);
    expect(panel.presses()).toEqual(["off"]);
    expect(panel.armed(0)).toBe(false);
  });

  it("accepts a second tap from 500 ms on", () => {
    const panel = open();
    panel.tap(0);
    panel.advance(499);
    panel.tap(0);
    expect(panel.presses()).toEqual([]);
    panel.advance(1);
    panel.tap(0);
    expect(panel.presses()).toEqual(["off"]);
  });

  it("counts the three seconds from the first tap, not from an ignored one", () => {
    const panel = open();
    panel.tap(0);
    panel.advance(400);
    panel.tap(0);
    panel.advance(2600);
    expect(panel.armed(0)).toBe(false);
    panel.tap(0);
    expect(panel.presses()).toEqual([]);
  });

  it("disarms when the screen goes off or the layout changes", () => {
    const panel = open();
    panel.tap(0);
    panel.push({ type: "power", screen: "off" });
    expect(panel.armed(0)).toBe(false);
    panel.push({ type: "power", screen: "on" });
    panel.tap(0);
    const old = panel.key(0);
    panel.push({ ...panel.layout, theme: "hifi" });
    expect(old.classes.has("armed")).toBe(false);
    panel.tap(0);
    expect(panel.presses()).toEqual([]);
  });

  it("disarms on an automatic page switch and never presses what moved under the finger", () => {
    const panel = open();
    panel.tap(0);
    panel.advance(600);
    panel.push({ type: "autoPage", id: "other" });
    expect(panel.armed(0)).toBe(false);
    expect(panel.label(0)).toBe("Off");
    panel.tapOther(); // the confirming tap, already on its way
    expect(panel.presses()).toEqual([]);
    panel.advance(1000);
    panel.tapOther(); // a deliberate tap on the new page
    expect(panel.presses()).toEqual(["elsewhere"]);
    // Back on the first page the button starts over.
    panel.push({ type: "autoPage", id: null });
    panel.tap(0);
    expect(panel.presses()).toEqual(["elsewhere"]);
    expect(panel.armed(0)).toBe(true);
  });

  it("says it in Spanish", () => {
    const panel = open("es-ES");
    panel.tap(0);
    expect(panel.label(0)).toBe("Toca otra vez");
  });
});
