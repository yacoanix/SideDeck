import { describe, expect, it } from "vitest";
import { historyKey, typingField } from "./keys";

const press = (key: string, extra: Partial<KeyboardEvent> = {}) => ({
  key,
  ctrlKey: true,
  shiftKey: false,
  altKey: false,
  ...extra,
});
const field = (tagName: string, type = "") => ({ tagName, type });

describe("editor keys", () => {
  it("undo and redo outside fields", () => {
    const button = field("BUTTON");
    expect(historyKey(press("z"), button)).toBe("undo");
    expect(historyKey(press("Z", { shiftKey: true }), button)).toBe("redo");
    expect(historyKey(press("y"), button)).toBe("redo");
    expect(historyKey(press("z", { ctrlKey: false }), button)).toBeNull();
    // AltGr is Ctrl+Alt on Windows.
    expect(historyKey(press("z", { altKey: true }), button)).toBeNull();
  });

  it("leave the browser's own undo to text fields", () => {
    for (const target of [field("INPUT", "text"), field("INPUT", "number"), field("TEXTAREA")]) {
      expect(historyKey(press("z"), target)).toBeNull();
    }
    expect(historyKey(press("z"), field("INPUT", "checkbox"))).toBe("undo");
    expect(historyKey(press("z"), field("INPUT", "color"))).toBe("undo");
  });

  it("know which fields change while being used", () => {
    expect(typingField(field("INPUT", "text"))).not.toBeNull();
    expect(typingField(field("INPUT", "checkbox"))).toBeNull();
    expect(typingField(field("SELECT"))).toBeNull();
    expect(typingField(null)).toBeNull();
  });
});
