import { describe, expect, it } from "vitest";
import {
  MAX_COMBO,
  addKey,
  formatCombo,
  hasMainKey,
  isModifier,
  keyNameFromCode,
  removeKey,
} from "./combo";

describe("key combo builder", () => {
  it("maps keyboard codes to key names of the Rust table", () => {
    expect(keyNameFromCode("KeyA")).toBe("a");
    expect(keyNameFromCode("Digit7")).toBe("7");
    expect(keyNameFromCode("F13")).toBe("f13");
    expect(keyNameFromCode("F24")).toBe("f24");
    expect(keyNameFromCode("F25")).toBeNull();
    expect(keyNameFromCode("Numpad3")).toBe("num3");
    expect(keyNameFromCode("ControlRight")).toBe("rctrl");
    expect(keyNameFromCode("MetaLeft")).toBe("win");
    expect(keyNameFromCode("Escape")).toBe("esc");
    expect(keyNameFromCode("ArrowUp")).toBe("up");
    expect(keyNameFromCode("AudioVolumeMute")).toBe("volumemute");
    expect(keyNameFromCode("LaunchMail")).toBeNull();
  });

  it("keeps modifiers first and ignores duplicates", () => {
    let combo: string[] = [];
    combo = addKey(combo, "c");
    combo = addKey(combo, "shift");
    combo = addKey(combo, "ctrl");
    combo = addKey(combo, "ctrl");
    expect(combo).toEqual(["ctrl", "shift", "c"]);
    expect(formatCombo(combo)).toBe("ctrl + shift + c");
  });

  it("limits the combination length", () => {
    let combo: string[] = [];
    for (const name of ["a", "b", "c", "d", "e", "f", "g", "h"]) combo = addKey(combo, name);
    expect(combo).toHaveLength(MAX_COMBO);
  });

  it("removes keys and classifies them", () => {
    expect(removeKey(["ctrl", "c"], "ctrl")).toEqual(["c"]);
    expect(isModifier("rwin")).toBe(true);
    expect(isModifier("esc")).toBe(false);
    expect(hasMainKey(["ctrl", "shift"])).toBe(false);
    expect(hasMainKey(["ctrl", "esc"])).toBe(true);
  });

  it("does not mutate its input", () => {
    const input = ["ctrl"];
    addKey(input, "c");
    expect(input).toEqual(["ctrl"]);
  });
});
