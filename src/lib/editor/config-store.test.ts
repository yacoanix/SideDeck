import { readFileSync } from "node:fs";
import vm from "node:vm";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...args: unknown[]) => invoke(...args) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

import { type Button, type Config, type Page, THEMES } from "../api/config";
import { ConfigStore, NOTE_MS, TYPING_MS } from "./config-store.svelte";
import { MAX_STEPS } from "./history";

const page = (id: string, buttons: Button[] = []): Page => ({
  id,
  name: id,
  columns: 4,
  rows: 3,
  buttons,
  indicators: [],
});

const config = (): Config => ({
  port: 47130,
  lanEnabled: false,
  lanPort: 47132,
  discovery: true,
  checkUpdates: true,
  adbAutoReverse: true,
  adbAutoOpen: false,
  theme: "dark",
  animation: "continuous",
  autoPages: true,
  sensors: { lhmEnabled: true, lhmPort: 8085, afterburnerEnabled: true },
  pages: [page("a", [{ id: "b1", label: "One" }]), page("b")],
  schemaVersion: 1,
});

interface Write {
  command: string;
  config: Config;
  args: Record<string, unknown>;
  done(): void;
  fail(message: string): void;
}

/** What the PC has received; with `hold`, each write waits to be answered by the test. */
let writes: Write[] = [];
let hold = false;
let failing = "";
let pc: Config;

function answer() {
  invoke.mockImplementation((command: string, args: Record<string, unknown>) => {
    if (command !== "save_config" && command !== "set_lan") throw new Error(command);
    return new Promise((resolve, reject) => {
      const sent =
        command === "save_config"
          ? (structuredClone(args.config) as Config)
          : { ...pc, lanEnabled: args.enabled as boolean, discovery: args.discovery as boolean };
      const write: Write = {
        command,
        args,
        config: sent,
        done: () => resolve((pc = structuredClone(sent))),
        fail: (message) => reject({ kind: "config", message }),
      };
      writes.push(write);
      if (failing) write.fail(failing);
      else if (!hold) write.done();
    });
  });
}

const settle = () => vi.advanceTimersByTimeAsync(0);

function loaded(): ConfigStore {
  const store = new ConfigStore();
  pc = config();
  store.load(config());
  return store;
}

const rename = (store: ConfigStore, name: string, typing: unknown = null) => {
  store.pages[0].name = name;
  store.pagesChanged(typing);
};

beforeEach(() => {
  vi.useFakeTimers();
  writes = [];
  hold = false;
  failing = "";
  invoke.mockReset();
  answer();
});
afterEach(() => vi.useRealTimers());

describe("settings", () => {
  it("apply at once and say so next to the control", async () => {
    const store = loaded();
    store.change("autoPages", { autoPages: false });
    expect(store.view?.autoPages).toBe(false);
    await settle();
    expect(writes.map((w) => w.config.autoPages)).toEqual([false]);
    expect(store.notes.autoPages).toEqual({ error: null });
    await vi.advanceTimersByTimeAsync(NOTE_MS);
    expect(store.notes.autoPages).toBeUndefined();
  });

  it("neither save nor lose a page edit that is not stored yet", async () => {
    const store = loaded();
    rename(store, "typing", {});
    store.change("theme", { theme: "crt" });
    await settle();
    expect(writes).toHaveLength(1);
    expect(writes[0].config.pages[0].name).toBe("a");
    expect(store.pages[0].name).toBe("typing");
    await vi.advanceTimersByTimeAsync(TYPING_MS);
    expect(writes[1].config.pages[0].name).toBe("typing");
    expect(writes[1].config.theme).toBe("crt");
  });

  it("go back to the stored value when the PC refuses, without touching the others", async () => {
    const store = loaded();
    hold = true;
    store.change("animation", { animation: "off" });
    store.change("autoPages", { autoPages: false });
    await settle();
    writes[0].fail("disk full");
    await settle();
    expect(store.view?.animation).toBe("continuous");
    expect(store.view?.autoPages).toBe(false);
    expect(store.notes.animation).toEqual({ error: "disk full" });
    // The next write does not carry the refused value.
    expect(writes[1].config.animation).toBe("continuous");
  });

  it("are written one at a time, each on top of what the last one stored", async () => {
    const store = loaded();
    hold = true;
    store.change("theme", { theme: "sport" });
    store.change("wifi", { lanEnabled: true });
    store.change("theme", { theme: "hifi" });
    await settle();
    expect(writes).toHaveLength(1);
    writes[0].done();
    await settle();
    expect(store.view).toMatchObject({ theme: "hifi", lanEnabled: true });
    expect(writes[1]).toMatchObject({
      command: "set_lan",
      args: { enabled: true, discovery: true },
    });
    writes[1].done();
    await settle();
    expect(writes[2].config).toMatchObject({ theme: "hifi", lanEnabled: true });
  });

  it("wait for a slider to stop", async () => {
    const store = loaded();
    for (const level of [20, 40, 60]) {
      store.change("brightness", { panelBrightness: level }, 400);
      await vi.advanceTimersByTimeAsync(100);
    }
    expect(writes).toHaveLength(0);
    expect(store.view?.panelBrightness).toBe(60);
    await vi.advanceTimersByTimeAsync(400);
    expect(writes.map((w) => w.config.panelBrightness)).toEqual([60]);
  });

  it("send a waiting change at once when asked to", async () => {
    const store = loaded();
    store.change("lhmPort", { sensors: { lhmPort: 9000 } }, 800);
    await store.flush();
    expect(writes[0].config.sensors).toEqual({
      lhmEnabled: true,
      lhmPort: 9000,
      afterburnerEnabled: true,
    });
  });

  it("never store a port that cannot work", async () => {
    const store = loaded();
    for (const lhmPort of [0, 70000, 1.5]) {
      store.change("lhmPort", { sensors: { lhmPort } });
    }
    await store.flush();
    expect(writes).toHaveLength(0);
    expect(store.view?.sensors.lhmPort).toBe(8085);
    expect(store.notes.lhmPort?.error).toBeTruthy();
  });

  it("store every theme, and the tablet knows each one", async () => {
    const source = readFileSync(new URL("../../../panel/faces.js", import.meta.url), "utf8");
    const sandbox: { window?: unknown; SDFaces?: { themeName(name: string): string } } = {};
    sandbox.window = sandbox;
    vm.runInNewContext(source, sandbox);
    const store = loaded();
    for (const theme of [...THEMES].reverse()) {
      store.change("theme", { theme });
      await settle();
      expect(pc.theme).toBe(theme);
      expect(store.view?.theme).toBe(theme);
      expect(sandbox.SDFaces?.themeName(theme)).toBe(theme);
    }
  });
});

describe("pages save by themselves", () => {
  it("at once for a gesture, after a pause while typing", async () => {
    const store = loaded();
    rename(store, "x");
    await settle();
    expect(writes).toHaveLength(1);
    const field = {};
    rename(store, "xy", field);
    await vi.advanceTimersByTimeAsync(TYPING_MS - 1);
    rename(store, "xyz", field);
    await vi.advanceTimersByTimeAsync(TYPING_MS - 1);
    expect(writes).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(writes[1].config.pages[0].name).toBe("xyz");
    expect(store.status).toEqual({ kind: "saved" });
  });

  it("at once when the field is left", async () => {
    const store = loaded();
    rename(store, "x", {});
    store.seal();
    await settle();
    expect(writes).toHaveLength(1);
  });

  it("not when nothing changed", async () => {
    const store = loaded();
    store.pagesChanged();
    rename(store, "x", {});
    rename(store, "a", {});
    await store.flush(true);
    expect(writes).toHaveLength(0);
    expect(store.dirty).toBe(false);
  });

  it("with the latest state winning, and the answer never overwriting newer edits", async () => {
    const store = loaded();
    hold = true;
    rename(store, "first");
    await settle();
    rename(store, "second");
    rename(store, "third");
    await settle();
    expect(writes).toHaveLength(1);
    writes[0].done();
    await settle();
    expect(store.pages[0].name).toBe("third");
    expect(writes).toHaveLength(2);
    expect(writes[1].config.pages[0].name).toBe("third");
    writes[1].done();
    await settle();
    expect(store.dirty).toBe(false);
    expect(writes).toHaveLength(2);
  });

  it("keep what was typed when a save fails, and retry it", async () => {
    const store = loaded();
    failing = "disk full";
    rename(store, "kept");
    await settle();
    expect(store.status).toEqual({ kind: "error", message: "disk full" });
    expect(store.pages[0].name).toBe("kept");
    expect(store.dirty).toBe(true);
    failing = "";
    store.retry();
    await settle();
    expect(pc.pages[0].name).toBe("kept");
    expect(store.dirty).toBe(false);
  });

  it("without a link to a deleted page, which stays in the draft", async () => {
    const store = loaded();
    store.pages[0].buttons[0].action = { kind: "openPage", pageId: "b" };
    store.pagesChanged();
    await settle();
    store.pages.pop();
    store.pagesChanged();
    await settle();
    expect(pc.pages).toHaveLength(1);
    expect(pc.pages[0].buttons[0].action).toBeUndefined();
    expect(store.pages[0].buttons[0].action).toEqual({ kind: "openPage", pageId: "b" });
    expect(store.dirty).toBe(false);
  });

  it("never over a config that was replaced from outside", async () => {
    const store = loaded();
    rename(store, "old", {});
    const imported = { ...config(), pages: [page("imported")] };
    pc = imported;
    store.load(imported);
    store.pagesChanged();
    await vi.advanceTimersByTimeAsync(TYPING_MS * 2);
    expect(writes).toHaveLength(0);
    expect(store.canUndo).toBe(false);
    expect(store.pages[0].id).toBe("imported");
  });

  it("keep the order with a replacement running in the queue", async () => {
    const store = loaded();
    let finish = () => {};
    void store.exclusive(() => new Promise<void>((resolve) => (finish = resolve)));
    rename(store, "later");
    await settle();
    expect(writes).toHaveLength(0);
    finish();
    await settle();
    expect(writes).toHaveLength(1);
  });
});

describe("undo", () => {
  it("goes back and forth one step per gesture, and saves each time", async () => {
    const store = loaded();
    rename(store, "one");
    rename(store, "two");
    await settle();
    store.undo();
    await settle();
    expect(store.pages[0].name).toBe("one");
    expect(pc.pages[0].name).toBe("one");
    store.undo();
    await settle();
    expect(pc.pages[0].name).toBe("a");
    expect(store.canUndo).toBe(false);
    store.redo();
    await settle();
    expect(pc.pages[0].name).toBe("one");
    expect(store.canRedo).toBe(true);
    rename(store, "new branch");
    expect(store.canRedo).toBe(false);
  });

  it("takes a field edit as one step", async () => {
    const store = loaded();
    const field = {};
    for (const name of ["n", "ne", "new"]) rename(store, name, field);
    store.seal();
    rename(store, "newer", field);
    store.undo();
    expect(store.pages[0].name).toBe("new");
    store.undo();
    expect(store.pages[0].name).toBe("a");
  });

  it("is recorded once even when the page reports the same state again", () => {
    const store = loaded();
    rename(store, "one");
    store.undo();
    // The effect of the page runs after an undo.
    store.pagesChanged();
    expect(store.canRedo).toBe(true);
  });

  it(`keeps ${MAX_STEPS} steps, well over fifty`, () => {
    const store = loaded();
    for (let i = 0; i < MAX_STEPS + 5; i++) rename(store, `n${i}`);
    let steps = 0;
    for (; store.canUndo; steps++) store.undo();
    expect(steps).toBe(MAX_STEPS);
    expect(MAX_STEPS).toBeGreaterThanOrEqual(50);
  });

  it("is offered after deleting, until something else changes", () => {
    const store = loaded();
    store.deleting();
    store.pages.pop();
    store.pagesChanged();
    expect(store.showDeleted).toBe(true);
    rename(store, "x");
    expect(store.showDeleted).toBe(false);
  });
});

describe("forms", () => {
  const link: Button = { id: "b2", label: "Two", action: { kind: "media", key: "next" } };

  it("replace a button by its id and add a new one to its page", async () => {
    const store = loaded();
    expect(store.applyButton({ id: "b1", label: "Changed" })).toBe(true);
    expect(store.applyButton({ id: "gone", label: "?" })).toBe(false);
    expect(store.placeButton("b", link, { x: 1, y: 1 })).toBe(true);
    store.pagesChanged();
    await settle();
    expect(pc.pages[0].buttons[0].label).toBe("Changed");
    expect(pc.pages[1].buttons[0]).toMatchObject({ id: "b2" });
  });

  it("apply what they hold before the window closes", async () => {
    const store = loaded();
    const off = store.onCommit(() => store.applyButton({ id: "b1", label: "From form" }));
    await store.flush(true);
    expect(pc.pages[0].buttons[0].label).toBe("From form");
    off();
  });

  it("leave an unfinished button out of what is stored", async () => {
    const store = loaded();
    store.keep("new", { pageId: "a", label: "", fields: {}, missing: ["target"] });
    rename(store, "other change");
    await settle();
    expect(pc.pages[0].buttons.map((b) => b.id)).toEqual(["b1"]);
    expect(pc.pages[0].name).toBe("other change");
  });
});
