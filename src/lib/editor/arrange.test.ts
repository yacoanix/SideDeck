import { describe, expect, it } from "vitest";
import type { Button, Page } from "../api/config";
import {
  type Arrangement,
  MAX_ELEMENTS,
  addIndicator,
  elements,
  moveElement,
  placeButton,
  removeElement,
  replaceButton,
  resizeElement,
  stepElement,
  swapElements,
  usesPlacement,
} from "./layout";
import { newButton, newPage } from "./model";
import { CATALOG } from "./testdata";

const button = (id: string, rect?: [number, number, number, number]): Button => ({
  ...newButton(),
  id,
  label: id.toUpperCase(),
  ...(rect ? { x: rect[0], y: rect[1], w: rect[2], h: rect[3] } : {}),
});

const grid = (columns: number, rows: number, buttons: Button[] = []): Page => ({
  ...newPage("t"),
  columns,
  rows,
  buttons,
});

function done(result: Arrangement): Page {
  if (!("page" in result)) throw new Error(result.kind);
  return result.page;
}

/** `id@x,y wxh` of every element, so a test reads the whole page at once. */
const layout = (page: Page) =>
  elements(page)
    .map(({ id, rect: r }) => `${id}@${r.x},${r.y} ${r.w}x${r.h}`)
    .sort();

const at = (x: number, y: number, w = 1, h = 1) => ({ x, y, w, h });
const SWAP = { kind: "blocked", reason: "swap" };
const BLOCKED = { kind: "blocked", reason: "blocked" };

describe("moving elements", () => {
  const plain = () => grid(3, 2, [button("a"), button("b")]);

  it("places the buttons only when a move needs coordinates", () => {
    const page = plain();
    const moved = moveElement(page, "a", at(2, 1));
    expect(moved.kind).toBe("move");
    expect(layout(done(moved))).toEqual(["a@2,1 1x1", "b@1,0 1x1"]);
    expect(page.buttons.every((b) => !("x" in b))).toBe(true);
    expect(usesPlacement(page)).toBe(false);
  });

  it("leaves the page alone when the element does not move or cannot", () => {
    const page = plain();
    expect(moveElement(page, "a", at(0, 0))).toEqual({ kind: "none" });
    expect(moveElement(page, "a", at(3, 0))).toEqual(BLOCKED);
    expect(moveElement(page, "a", at(0, -1))).toEqual(BLOCKED);
    expect(moveElement(page, "missing", at(2, 1))).toEqual(BLOCKED);
    expect(usesPlacement(page)).toBe(false);
  });

  it("keeps every property and id of a moved button", () => {
    const rich: Button = {
      id: "a",
      label: "Mic",
      icon: "x",
      image: "c".repeat(64),
      color: "#fff",
      action: { kind: "micMute", mode: "toggle" },
    };
    const moved = done(moveElement(grid(3, 2, [rich]), "a", at(1, 1)));
    expect(moved.buttons).toEqual([{ ...rich, ...at(1, 1) }]);
    const edited = replaceButton(moved, 0, { ...rich, label: "New" });
    expect(edited.buttons[0]).toMatchObject({ id: "a", label: "New", x: 1, y: 1 });
  });

  it("refuses to place an index page that the PC would reject", () => {
    const crowded = grid(2, 1, [button("a"), button("b"), button("c")]);
    expect(moveElement(crowded, "c", at(0, 0))).toEqual(BLOCKED);
    expect(resizeElement(crowded, "a", at(0, 0, 1, 2))).toEqual(BLOCKED);
    const many = grid(
      12,
      12,
      Array.from({ length: MAX_ELEMENTS + 1 }, (_, i) => button(`b${i}`)),
    );
    expect(moveElement(many, "b0", at(11, 11))).toEqual({ kind: "blocked", reason: "count" });
    // Reordering needs no coordinates, so it still works.
    expect(swapElements(crowded, "a", "c").kind).toBe("swap");
    expect(swapElements(many, "b0", "b1").kind).toBe("swap");
  });

  it("resizes into free cells only", () => {
    const page = plain();
    expect(layout(done(resizeElement(page, "a", at(0, 0, 1, 2))))).toEqual([
      "a@0,0 1x2",
      "b@1,0 1x1",
    ]);
    expect(resizeElement(page, "a", at(0, 0, 2, 1))).toEqual(BLOCKED);
    expect(resizeElement(page, "a", at(0, 0, 0, 1))).toEqual(BLOCKED);
  });
});

describe("swapping elements", () => {
  it("reorders an index page without giving it coordinates", () => {
    const page = grid(3, 2, [button("a"), button("b"), button("c")]);
    const next = done(moveElement(page, "a", at(2, 0), "c"));
    expect(next.buttons.map((b) => b.id)).toEqual(["c", "b", "a"]);
    expect(usesPlacement(next)).toBe(false);
    expect(page.buttons.map((b) => b.id)).toEqual(["a", "b", "c"]);
  });

  it("trades same sized elements, buttons and indicators alike", () => {
    const base = grid(4, 1, [button("a", [0, 0, 2, 1])]);
    const result = addIndicator(base, "i", "text", CATALOG);
    if (!result.ok) throw new Error(result.reason);
    const next = done(swapElements(result.page, "a", "i"));
    expect(layout(next)).toEqual(["a@2,0 2x1", "i@0,0 2x1"]);
    expect(next.buttons[0].label).toBe("A");
    expect(next.indicators[0].sensor).toBe(result.page.indicators[0].sensor);
  });

  it("trades different sizes when both end in free cells", () => {
    const apart = grid(4, 3, [button("a", [0, 0, 2, 2]), button("b", [3, 2, 1, 1])]);
    // At the other corner the big one would leave the grid.
    expect(swapElements(apart, "a", "b")).toEqual(SWAP);
    const roomy = grid(5, 4, apart.buttons);
    expect(layout(done(swapElements(roomy, "a", "b")))).toEqual(["a@3,2 2x2", "b@0,0 1x1"]);
  });

  it("reverses neighbours of different widths within the same span", () => {
    const row = grid(3, 1, [button("a", [0, 0, 1, 1]), button("b", [1, 0, 2, 1])]);
    expect(layout(done(swapElements(row, "a", "b")))).toEqual(["a@2,0 1x1", "b@0,0 2x1"]);
    expect(layout(done(swapElements(row, "b", "a")))).toEqual(["a@2,0 1x1", "b@0,0 2x1"]);
    const column = grid(1, 3, [button("a", [0, 0, 1, 2]), button("b", [0, 2, 1, 1])]);
    expect(layout(done(swapElements(column, "a", "b")))).toEqual(["a@0,1 1x2", "b@0,0 1x1"]);
  });

  it("refuses a swap that would cover a third element", () => {
    const page = grid(4, 2, [
      button("a", [0, 0, 1, 1]),
      button("big", [2, 0, 2, 2]),
      button("c", [1, 1, 1, 1]),
    ]);
    expect(swapElements(page, "a", "big")).toEqual(SWAP);
    expect(moveElement(page, "a", at(2, 0), "big")).toEqual(SWAP);
    expect(swapElements(page, "a", "a")).toEqual(SWAP);
  });
});

describe("keyboard steps", () => {
  it("moves into free cells and swaps with the neighbour in the way", () => {
    const page = grid(3, 2, [button("a"), button("b")]);
    const swapped = stepElement(page, "a", 1, 0);
    expect(swapped).toMatchObject({ kind: "swap", other: "b" });
    expect(usesPlacement(done(swapped))).toBe(false);
    expect(layout(done(stepElement(page, "a", 0, 1)))).toEqual(["a@0,1 1x1", "b@1,0 1x1"]);
    expect(stepElement(page, "a", -1, 0)).toEqual(BLOCKED);
    expect(stepElement(page, "a", 0, -1)).toEqual(BLOCKED);
  });

  it("jumps a wider neighbour and refuses when two are in the way", () => {
    const page = grid(3, 1, [button("a", [0, 0, 1, 1]), button("b", [1, 0, 2, 1])]);
    expect(layout(done(stepElement(page, "a", 1, 0)))).toEqual(["a@2,0 1x1", "b@0,0 2x1"]);
    const two = grid(2, 2, [
      button("a", [0, 0, 2, 1]),
      button("b", [0, 1, 1, 1]),
      button("c", [1, 1, 1, 1]),
    ]);
    expect(stepElement(two, "a", 0, 1)).toEqual(BLOCKED);
  });
});

describe("adding and removing by cell", () => {
  it("adds at the next index without coordinates, elsewhere with them", () => {
    const page = grid(3, 2, [button("a")]);
    const next = placeButton(page, button("n"), { x: 1, y: 0 });
    expect(next.ok && next.page.buttons[1]).not.toHaveProperty("x");
    const far = placeButton(page, button("n"), { x: 2, y: 1 });
    if (!far.ok) throw new Error(far.reason);
    expect(layout(far.page)).toEqual(["a@0,0 1x1", "n@2,1 1x1"]);
  });

  it("falls back to the first free cell and reports a full page", () => {
    const page = grid(2, 1, [button("a", [0, 0, 1, 1])]);
    const taken = placeButton(page, button("n"), { x: 0, y: 0 });
    expect(taken.ok && taken.page.buttons[1]).toMatchObject({ x: 1, y: 0 });
    const full = grid(1, 1, [button("a")]);
    expect(placeButton(full, button("n"), { x: 0, y: 0 })).toEqual({ ok: false, reason: "room" });
  });

  it("removes without shifting, keeping the page unplaced when nothing would", () => {
    const page = grid(3, 1, [button("a"), button("b")]);
    expect(usesPlacement(removeElement(page, "b"))).toBe(false);
    expect(layout(removeElement(page, "a"))).toEqual(["b@1,0 1x1"]);
    const crowded = grid(1, 1, [button("a"), button("b")]);
    expect(usesPlacement(removeElement(crowded, "a"))).toBe(false);
  });
});
