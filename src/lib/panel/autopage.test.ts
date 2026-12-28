import { readFileSync } from "node:fs";
import vm from "node:vm";
import { describe, expect, it } from "vitest";

/* Automatic page switching: the state machine of core.js and its wiring in the real panel.js. */

const read = (name: string) =>
  readFileSync(new URL(`../../../panel/${name}`, import.meta.url), "utf8");

interface Place {
  id: string;
  folders: string[];
}
interface AutoPage {
  set(id: string | null): void;
  apply(): void;
  manual(): void;
  layout(): void;
}

function machine() {
  const sandbox: Record<string, unknown> = {};
  sandbox.window = sandbox;
  vm.runInNewContext(read("core.js"), sandbox);
  const core = sandbox.SDCore as { makeAutoPage(host: unknown): AutoPage };
  const screen = {
    at: "home",
    folders: [] as string[],
    pages: new Set(["home", "deck", "obs", "game"]),
    touching: false,
    moves: [] as string[],
  };
  const move = (id: string, folders: string[]) => {
    screen.at = id;
    screen.folders = folders;
    screen.moves.push(id);
  };
  const auto = core.makeAutoPage({
    busy: () => screen.touching,
    has: (id: string) => screen.pages.has(id),
    place: () => ({ id: screen.at, folders: screen.folders.slice() }),
    show: (id: string) => move(id, []),
    restore: (back: Place) => screen.pages.has(back.id) && move(back.id, back.folders),
  });
  const user = (id: string) => {
    auto.manual();
    screen.at = id;
    screen.folders = [];
  };
  return { auto, screen, user };
}

describe("automatic page state", () => {
  it("shows the wanted page and returns to where the user was", () => {
    const { auto, screen, user } = machine();
    user("deck");
    screen.folders = ["tools"];
    auto.set("obs");
    expect(screen.at).toBe("obs");
    auto.set("game");
    expect(screen.at).toBe("game");
    auto.set(null);
    expect([screen.at, screen.folders]).toEqual(["deck", ["tools"]]);
    auto.set(null);
    expect(screen.moves).toEqual(["obs", "game", "deck"]);
  });

  it("leaves the user alone after a manual change until the wish changes", () => {
    const { auto, screen, user } = machine();
    auto.set("obs");
    user("deck");
    auto.set("obs"); // a reconnection repeats the state
    auto.apply();
    expect(screen.at).toBe("deck");
    auto.set(null); // and it is not sent back
    expect(screen.at).toBe("deck");
    auto.set("obs");
    expect(screen.at).toBe("obs");
    user("game");
    auto.set("deck"); // another match moves it again, and returns to the user's choice
    expect(screen.at).toBe("deck");
    auto.set(null);
    expect(screen.at).toBe("game");
  });

  it("waits for the finger to lift and only applies what still holds", () => {
    const { auto, screen } = machine();
    screen.touching = true;
    auto.set("obs");
    auto.set(null);
    screen.touching = false;
    auto.apply();
    expect(screen.moves).toEqual([]);
    screen.touching = true;
    auto.set("obs");
    expect(screen.at).toBe("home");
    screen.touching = false;
    auto.apply();
    expect(screen.at).toBe("obs");
  });

  it("lets a manual change in the same gesture beat the wish that was waiting", () => {
    const { auto, screen, user } = machine();
    screen.touching = true;
    auto.set("obs");
    user("deck");
    screen.touching = false;
    auto.apply();
    expect([screen.at, screen.moves]).toEqual(["deck", []]);
    auto.set("obs"); // the same wish again changes nothing
    expect(screen.at).toBe("deck");
    auto.set("game");
    expect(screen.at).toBe("game");
  });

  it("does not go back after a manual change made while the end of a match was waiting", () => {
    const { auto, screen, user } = machine();
    auto.set("obs");
    screen.touching = true;
    auto.set(null);
    user("deck");
    screen.touching = false;
    auto.apply();
    expect([screen.at, screen.moves]).toEqual(["deck", ["obs"]]);
    auto.set("obs");
    expect(screen.at).toBe("obs");
  });

  it("applies a wish that arrives after the manual change of a gesture", () => {
    const { auto, screen, user } = machine();
    screen.touching = true;
    user("deck");
    auto.set("obs");
    screen.touching = false;
    auto.apply();
    expect(screen.at).toBe("obs");
  });

  it("waits for a page the layout does not have yet", () => {
    const { auto, screen } = machine();
    auto.set("new");
    expect(screen.moves).toEqual([]);
    screen.pages.add("new");
    auto.layout();
    expect(screen.at).toBe("new");
  });

  it("goes back when a new layout removes the shown page", () => {
    const { auto, screen } = machine();
    auto.set("obs");
    screen.pages.delete("obs");
    auto.layout();
    expect(screen.at).toBe("home");
    auto.set(null);
    expect(screen.moves).toEqual(["obs", "home"]);
  });
});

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

const DECK = {
  id: "deck",
  columns: 3,
  rows: 1,
  buttons: [
    { id: "k1", label: "Key" },
    {
      id: "dir",
      label: "Folder",
      action: { kind: "folder", pages: [{ id: "sub", columns: 1, rows: 1, buttons: [] }] },
    },
    { id: "link", label: "Link", action: { kind: "openPage", pageId: "home" } },
  ],
};
const PAGES = [
  { id: "home", columns: 1, rows: 1, buttons: [] },
  DECK,
  { id: "obs", columns: 1, rows: 1, buttons: [] },
];

function panel() {
  const ids: Record<string, FakeElement> = {};
  const byId = (id: string) => (ids[id] ??= new FakeElement());
  const doc = new FakeElement();
  const timers = new Map<number, () => void>();
  let nextTimer = 1;
  type Socket = {
    onopen?: () => void;
    onmessage?: (e: { data: string }) => void;
    onclose?: (e: { code: number }) => void;
  };
  const sockets: Socket[] = [];
  const sandbox: Record<string, unknown> = {
    localStorage: { removeItem() {} },
    WebSocket: class {
      readyState = 1;
      constructor() {
        sockets.push(this as Socket);
      }
      send() {}
    },
    SideDeck: { getToken: () => "token" },
    location: { protocol: "https:", host: "localhost:47130" },
    navigator: { language: "en" },
    document: {
      getElementById: byId,
      querySelectorAll: () => [],
      createElement: () => new FakeElement(),
      addEventListener: (type: string, f: Listener) => doc.addEventListener(type, f),
      documentElement: new FakeElement(),
      body: new FakeElement(),
      hidden: false,
    },
    setTimeout: (f: () => void) => {
      timers.set(nextTimer, f);
      return nextTimer++;
    },
    clearTimeout: (id: number) => timers.delete(id),
    addEventListener() {},
  };
  sandbox.window = sandbox;
  for (const file of ["core.js", "faces.js", "indicators.js", "panel.js"]) {
    vm.runInNewContext(read(file), sandbox, { filename: file });
  }
  const receive = (msg: unknown) => sockets.at(-1)!.onmessage?.({ data: JSON.stringify(msg) });
  const layout = (pages: unknown[] = PAGES) => receive({ type: "layout", theme: "dark", pages });
  const want = (id: unknown) => receive({ type: "autoPage", id });
  const flush = () => {
    const due = [...timers];
    timers.clear();
    for (const [, f] of due) f();
  };
  const track = byId("track");
  /** Position of the page on screen. */
  const at = () => -Number(/(-?\d+)%/.exec(String(track.style.transform))![1]) / 100 || 0;
  const nav = (i: number) => byId("nav").children[i].emit("click");
  const reconnect = () => {
    sockets.at(-1)!.onclose?.({ code: 1001 });
    flush();
  };
  sockets[0].onopen?.();
  layout();
  /** One finger gesture: `during` runs while it is down, `end` is what it turns into. */
  const gesture = (during: () => void, end: () => void = () => {}) => {
    doc.emit("touchstart", { touches: [{}] });
    during();
    end();
    doc.emit("touchend", { touches: [] });
    flush();
  };
  const swipe = (from: number, to: number) => {
    const view = byId("view");
    const point = (x: number, t: number) => ({
      touches: [{ clientX: x, clientY: 100 }],
      timeStamp: t,
    });
    view.emit("touchstart", point(from, 0));
    view.emit("touchmove", point(to, 100));
    view.emit("touchend", { timeStamp: 100 });
  };
  /** Taps a button of the deck page. */
  const tap = (i: number) => track.children[1].children[i].emit("click");
  const folderOpen = () => !byId("folder").hidden;
  return { at, nav, want, layout, flush, gesture, swipe, tap, folderOpen, reconnect, sockets, doc };
}

describe("panel automatic switching", () => {
  it("switches to the named page and returns", () => {
    const p = panel();
    p.nav(1);
    p.want("obs");
    expect(p.at()).toBe(2);
    p.want(null);
    expect(p.at()).toBe(1);
  });

  it("respects a page chosen by hand", () => {
    const p = panel();
    p.want("obs");
    p.nav(1);
    p.want("obs");
    expect(p.at()).toBe(1);
    p.want(null);
    expect(p.at()).toBe(1);
  });

  it("ignores ids it does not have and values that are not ids", () => {
    const p = panel();
    for (const id of ["nope", "__proto__", "constructor", 2, { id: "obs" }]) p.want(id);
    expect(p.at()).toBe(0);
  });

  it("waits until the finger is lifted and the tap delivered", () => {
    const p = panel();
    p.doc.emit("touchstart", { touches: [{}] });
    p.want("obs");
    p.doc.emit("touchend", { touches: [] });
    expect(p.at()).toBe(0);
    p.flush();
    expect(p.at()).toBe(2);
  });

  it.each([
    ["a swipe", (p: ReturnType<typeof panel>) => p.swipe(800, 200), 2, false],
    ["a bar tap", (p: ReturnType<typeof panel>) => p.nav(0), 0, false],
    ["opening a folder", (p: ReturnType<typeof panel>) => p.tap(1), 1, true],
    ["a page link", (p: ReturnType<typeof panel>) => p.tap(2), 0, false],
  ])("keeps the choice made with %s over a waiting switch", (_name, act, page, folder) => {
    const p = panel();
    p.nav(1);
    // The wish is a page none of the gestures goes to.
    p.layout([...PAGES, { id: "game", columns: 1, rows: 1, buttons: [] }]);
    p.gesture(
      () => p.want("game"),
      () => act(p),
    );
    expect([p.at(), p.folderOpen()]).toEqual([page, folder]);
  });

  it("applies the waiting switch after a gesture without a page change", () => {
    const p = panel();
    p.nav(1);
    p.gesture(
      () => p.want("obs"),
      () => p.tap(0),
    );
    expect(p.at()).toBe(2);
  });

  it("stays on a page chosen while the end of a match was waiting", () => {
    const p = panel();
    p.nav(1);
    p.want("obs");
    p.gesture(
      () => p.want(null),
      () => p.nav(0),
    );
    expect(p.at()).toBe(0);
  });

  it("does not move again after reconnecting to the same state", () => {
    const p = panel();
    p.want("obs");
    p.nav(0);
    p.reconnect();
    expect(p.sockets).toHaveLength(2);
    p.sockets[1].onopen?.();
    p.layout();
    p.want("obs");
    expect(p.at()).toBe(0);
  });

  it("keeps the page across a new layout and leaves it when it is removed", () => {
    const p = panel();
    p.nav(1);
    p.want("obs");
    p.flush(); // the slide ends: a layout waits for that
    p.layout([PAGES[2], PAGES[0], PAGES[1]]);
    expect(p.at()).toBe(0);
    p.layout([PAGES[0], PAGES[1]]);
    expect(p.at()).toBe(1);
  });
});
