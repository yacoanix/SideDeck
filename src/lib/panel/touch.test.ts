import { readFileSync } from "node:fs";
import vm from "node:vm";
import { describe, expect, it } from "vitest";

/* Swiping and tapping on the real panel.js, with the browser rules that matter here (measured in
 * Chromium with touch emulation):
 *  - a finger that stays inside the tap slop sends no touchmove to the page and ends in a click;
 *  - a drag never ends in a click;
 *  - a quick drag whose touchmove is not prevented becomes a fling, even with `touch-action: none`,
 *    and the next tap is spent stopping it: no click is sent for it. */

const read = (name: string) =>
  readFileSync(new URL(`../../../panel/${name}`, import.meta.url), "utf8");

type Listener = (event: Record<string, unknown>) => void;

/** An element that keeps its children and listeners; everything else is inert. */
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

function open() {
  const ids: Record<string, FakeElement> = {};
  const byId = (id: string) => (ids[id] ??= new FakeElement());
  const sent: string[] = [];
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
    navigator: { language: "en" },
    document: {
      getElementById: byId,
      querySelectorAll: () => [],
      createElement: () => new FakeElement(),
      addEventListener() {},
      documentElement: new FakeElement(),
      body: new FakeElement(),
      hidden: false,
    },
    setTimeout: () => 0,
    clearTimeout() {},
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
      { id: "sensors", columns: 1, rows: 1, buttons: [] },
      { id: "deck", columns: 1, rows: 1, buttons: [{ id: "k1", label: "Key" }] },
    ],
  };
  socket.onopen?.();
  socket.onmessage?.({ data: JSON.stringify(layout) });

  const view = byId("view");
  const track = byId("track");
  const key = () => track.children[1].children[0];
  let flinging = false;
  let now = 0;

  const point = (x: number) => ({ touches: [{ clientX: x, clientY: 100 }], timeStamp: now });

  /** A finger travels from `from` to `to` in a few quick steps, starting on `target`. */
  function drag(from: number, to: number, target?: FakeElement) {
    flinging = false;
    view.emit("touchstart", point(from));
    let claimed = false;
    const inSlop = Math.abs(to - from) < 15;
    for (let step = 1; step <= 4 && !inSlop; step++) {
      now += 10;
      view.emit("touchmove", {
        ...point(from + ((to - from) * step) / 4),
        cancelable: true,
        preventDefault: () => (claimed = true),
      });
    }
    view.emit("touchend", { timeStamp: now });
    if (inSlop) target?.emit("click");
    else flinging = !claimed;
  }

  function tap() {
    const swallowed = flinging;
    flinging = false;
    view.emit("touchstart", point(500));
    view.emit("touchend", { timeStamp: now });
    if (!swallowed) key().emit("click");
  }

  const presses = () => sent.filter((s) => s.includes('"press"'));
  return { drag, tap, key, presses, track };
}

describe("panel swipe and tap", () => {
  it("sends one press for the first tap right after swiping to a page", () => {
    const panel = open();
    panel.drag(800, 200);
    expect(panel.track.style.transform).toContain("-100%");
    panel.tap();
    expect(panel.presses()).toEqual([JSON.stringify({ type: "press", id: "k1" })]);
  });

  it("never presses the button a swipe starts on", () => {
    const panel = open();
    panel.drag(800, 200);
    panel.drag(500, 900, panel.key());
    expect(panel.presses()).toEqual([]);
  });

  it("ignores a click that follows a swipe within the same gesture", () => {
    const panel = open();
    panel.drag(800, 200);
    panel.drag(500, 560, panel.key());
    panel.key().emit("click");
    expect(panel.presses()).toEqual([]);
    panel.tap();
    expect(panel.presses()).toHaveLength(1);
  });
});
