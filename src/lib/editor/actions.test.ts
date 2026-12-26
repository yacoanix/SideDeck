import { describe, expect, it } from "vitest";
import type { Action, Button, MacroStep } from "../api/config";
import {
  ACTION_KINDS,
  LIMITS,
  STEP_KINDS,
  alwaysConfirms,
  buttonIssues,
  canConfirm,
  defaultAction,
  deviceIssues,
  deviceRows,
  macroIssues,
  newStepDraft,
  textIssues,
  tidyButton,
  toStep,
  toStepDraft,
  toggleDevice,
  volumeIssues,
} from "./model";

const messages = (steps: MacroStep[]) => macroIssues(steps).map((i) => i.message);
const delay = (ms: number): MacroStep => ({ kind: "delay", ms });
const button = (action: Action, confirm?: boolean): Button => ({
  id: "b",
  label: "L",
  action,
  confirm,
});

describe("text, system and macro actions", () => {
  it("validates text like the PC", () => {
    const of = (text: string) => textIssues(text).map((i) => i.message);
    expect(of("a\n\tb \u{1F600}")).toEqual([]);
    expect(of("")).toEqual(["error.text.empty"]);
    expect(of("\u{1F600}".repeat(LIMITS.text))).toEqual([]);
    expect(of("a".repeat(LIMITS.text + 1))).toEqual(["error.text.long"]);
    for (const bad of ["a\r\n", "\0", "\u001b", "\u007f", "\u0085"]) {
      expect(of(bad)).toEqual(["error.text.control"]);
    }
  });

  it("checks the step count, each delay and their total", () => {
    expect(messages([])).toEqual(["error.macro.empty"]);
    expect(messages(Array<MacroStep>(LIMITS.macroSteps).fill(delay(10)))).toEqual([]);
    expect(messages(Array<MacroStep>(LIMITS.macroSteps + 1).fill(delay(10)))).toEqual([
      "error.macro.size",
    ]);
    for (const ms of [9, 10_001, 0, 10.5]) {
      expect(messages([delay(ms)])).toEqual(["error.macro.delay"]);
    }
    expect(messages([delay(10_000), delay(10_000), delay(10_000)])).toEqual([]);
    expect(messages([delay(10_000), delay(10_000), delay(10_000), delay(10)])).toEqual([
      "error.macro.total",
    ]);
  });

  it("points at the step that is wrong", () => {
    const issues = macroIssues([delay(10), { kind: "keys", combo: [] }]);
    expect(issues).toEqual([{ field: "combo", message: "error.combo.size", step: 1 }]);
  });

  it("round-trips every step kind through its draft, in order", () => {
    const steps: MacroStep[] = [
      { kind: "keys", combo: ["ctrl", "a"] },
      { kind: "text", text: " keep spaces \n" },
      { kind: "media", key: "next" },
      { kind: "micMute", mode: "mute" },
      { kind: "volume", level: 0 },
      { kind: "audioOutput", devices: [{ id: "a", name: "A" }] },
      { kind: "launch", target: "a.exe", args: ["x y"], cwd: null },
      delay(250),
    ];
    expect(steps.map((s) => toStep(toStepDraft(s)))).toEqual(steps);
  });

  it("gives new steps unique keys and fails validation while a delay is empty", () => {
    expect(newStepDraft("delay").key).not.toBe(newStepDraft("delay").key);
    for (const kind of STEP_KINDS) expect(toStep(newStepDraft(kind)).kind).toBe(kind);
    expect(messages([toStep({ ...newStepDraft("delay"), ms: null })])).toEqual([
      "error.macro.delay",
    ]);
  });

  it("has a default for every action kind", () => {
    for (const kind of ACTION_KINDS) expect(defaultAction(kind, ["p"]).kind).toBe(kind);
    expect(
      buttonIssues({ button: button(defaultAction("macro", [])), pageIds: new Set() }),
    ).toEqual([{ field: "steps", message: "error.macro.empty" }]);
  });

  it("saves confirm only when it is on and the button does something on the PC", () => {
    const lock: Action = { kind: "system", command: "lock" };
    expect(tidyButton(button(lock, true)).confirm).toBe(true);
    expect(tidyButton(button(lock, false))).not.toHaveProperty("confirm");
    expect(tidyButton(button(lock))).not.toHaveProperty("confirm");
    expect(tidyButton(button({ kind: "openPage", pageId: "p" }, true))).not.toHaveProperty(
      "confirm",
    );
    expect(canConfirm(null)).toBe(false);
  });

  it("forces confirmation for restart and shutdown only", () => {
    expect(alwaysConfirms({ kind: "system", command: "restart" })).toBe(true);
    expect(alwaysConfirms({ kind: "system", command: "shutdown" })).toBe(true);
    expect(alwaysConfirms({ kind: "system", command: "sleep" })).toBe(false);
    expect(alwaysConfirms(null)).toBe(false);
  });
});

describe("sound actions", () => {
  const device = (id: string) => ({ id, name: `Device ${id}` });
  const of = (ids: string[]) => deviceIssues(ids.map(device)).map((i) => i.message);

  it("validates the level and the device list like the PC", () => {
    expect([0, 100].flatMap(volumeIssues)).toEqual([]);
    for (const level of [-1, 101, 1.5]) expect(volumeIssues(level)).toHaveLength(1);
    expect(of(["a"])).toEqual([]);
    expect(of([])).toEqual(["error.audio.empty"]);
    expect(of(["a", "a"])).toEqual(["error.audio.invalid"]);
    expect(of([""])).toEqual(["error.audio.invalid"]);
    expect(of("123456789".split(""))).toEqual(["error.audio.size"]);
    expect(macroIssues([{ kind: "audioOutput", devices: [] }])[0].step).toBe(0);
  });

  it("lists saved devices that are missing by name, only once the PC has answered", () => {
    const chosen = [device("gone"), device("b")];
    expect(deviceRows([device("a"), device("b")], chosen)).toEqual([
      { device: device("a"), order: 0, offline: false },
      { device: device("b"), order: 2, offline: false },
      { device: device("gone"), order: 1, offline: true },
    ]);
    expect(deviceRows(null, chosen).map((r) => r.offline)).toEqual([false, false]);
  });

  it("keeps the order in which devices were ticked", () => {
    const two = toggleDevice(toggleDevice([], device("b"), true), device("a"), true);
    expect(two.map((d) => d.id)).toEqual(["b", "a"]);
    expect(toggleDevice(two, device("b"), false)).toEqual([device("a")]);
  });
});
