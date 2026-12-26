import { describe, expect, it } from "vitest";
import type { Button, Page, SensorInfo } from "../api/config";
import {
  MAX_ELEMENTS,
  addButton,
  addIndicator,
  buttonRect,
  duplicateIndicator,
  elements,
  firstFit,
  fits,
  removeElement,
  replaceButton,
  replaceIndicator,
  resizeGrid,
  restyle,
  setRect,
  usesPlacement,
} from "./layout";
import { newButton, newPage, tidyButton } from "./model";
import { CATALOG } from "./testdata";

const catalog: SensorInfo[] = CATALOG;

const button = (id: string, rect?: [number, number, number, number]): Button => ({
  ...newButton(),
  id,
  ...(rect ? { x: rect[0], y: rect[1], w: rect[2], h: rect[3] } : {}),
});

const grid = (columns: number, rows: number, buttons: Button[] = []): Page => ({
  ...newPage("t"),
  columns,
  rows,
  buttons,
});

function added(result: ReturnType<typeof addIndicator>): Page {
  if (!result.ok) throw new Error(result.reason);
  return result.page;
}

describe("page layout", () => {
  it("keeps a button's image through apply, move and resize", () => {
    const image = "c".repeat(64);
    const legacy = grid(3, 2, [button("a")]);
    const edited = tidyButton({ ...button("a"), label: "x", image });
    expect(replaceButton(legacy, 0, edited).buttons[0].image).toBe(image);

    const placed = grid(4, 3, [{ ...button("a", [0, 0, 1, 1]), image }]);
    const applied = replaceButton(placed, 0, tidyButton({ ...placed.buttons[0], label: "y" }));
    expect(applied.buttons[0]).toMatchObject({ image, x: 0, y: 0, w: 1, h: 1 });
    const moved = setRect(applied, "a", { x: 2, y: 1, w: 2, h: 2 });
    expect(moved?.buttons[0]).toMatchObject({ image, x: 2, y: 1, w: 2, h: 2 });
    expect(resizeGrid(moved as Page, 6, 4)?.buttons[0].image).toBe(image);
    expect(resizeGrid(legacy, 6, 4)?.buttons[0]).toEqual(legacy.buttons[0]);
  });

  it("treats pages without indicators or placed buttons as index based", () => {
    const legacy = grid(3, 2, [button("a"), button("b")]);
    expect(usesPlacement(legacy)).toBe(false);
    expect(usesPlacement(grid(3, 2, [button("a", [1, 1, 1, 1])]))).toBe(true);
    expect(usesPlacement(added(addIndicator(legacy, "i", "ring", catalog)))).toBe(true);
    expect(buttonRect(button("x"), 4, 3)).toEqual({ x: 1, y: 1, w: 1, h: 1 });
  });

  it("detects collisions and the grid edge, ignoring the moved element", () => {
    const page = grid(4, 3, [button("a", [0, 0, 2, 2]), button("b", [2, 0, 1, 1])]);
    expect(fits(page, { x: 3, y: 0, w: 1, h: 1 })).toBe(true);
    expect(fits(page, { x: 1, y: 1, w: 1, h: 1 })).toBe(false);
    expect(fits(page, { x: 1, y: 1, w: 1, h: 1 }, "a")).toBe(true);
    expect(fits(page, { x: 3, y: 0, w: 2, h: 1 })).toBe(false);
    expect(fits(page, { x: -1, y: 2, w: 1, h: 1 })).toBe(false);
  });

  it("finds the first free spot row by row", () => {
    const page = grid(3, 2, [button("a", [0, 0, 1, 1])]);
    expect(firstFit(page, { w: 1, h: 1 })).toEqual({ x: 1, y: 0, w: 1, h: 1 });
    expect(firstFit(page, { w: 3, h: 1 })).toEqual({ x: 0, y: 1, w: 3, h: 1 });
    expect(firstFit(page, { w: 3, h: 2 })).toBeNull();
  });

  it("moves and resizes without overlaps, keeping index buttons where they were", () => {
    const page = added(addIndicator(grid(6, 4, [button("a")]), "i", "needle", catalog));
    expect(page.buttons[0]).toMatchObject({ x: 0, y: 0, w: 1, h: 1 });
    expect(page.indicators[0]).toMatchObject({ x: 1, y: 0, w: 3, h: 3 });
    expect(setRect(page, "i", { x: 0, y: 0, w: 3, h: 3 })).toBeNull();
    expect(setRect(page, "i", { x: 2, y: 1, w: 3, h: 3 })?.indicators[0]).toMatchObject({
      x: 2,
      y: 1,
    });
    // Below the needle's minimum size.
    expect(setRect(page, "i", { x: 1, y: 0, w: 1, h: 3 })).toBeNull();
    expect(setRect(page, "a", { x: 5, y: 3, w: 1, h: 1 })?.buttons[0]).toMatchObject({ x: 5 });
    expect(setRect(page, "missing", { x: 0, y: 3, w: 1, h: 1 })).toBeNull();
  });

  it("removes an element without shifting the others", () => {
    const page = grid(3, 2, [button("a"), button("b")]);
    const next = removeElement(page, "a");
    expect(elements(next)).toHaveLength(1);
    expect(next.buttons[0]).toMatchObject({ id: "b", x: 1, y: 0 });
    expect(page.buttons).toHaveLength(2);
  });

  it("adds at the default size, falls back to the minimum and reports no room", () => {
    const small = added(addIndicator(grid(2, 2), "i", "needle", catalog));
    expect(small.indicators[0]).toMatchObject({ w: 2, h: 2 });
    expect(addButton(small, button("b"))).toEqual({ ok: false, reason: "room" });
    expect(addIndicator(grid(1, 1), "i", "cores", catalog)).toEqual({ ok: false, reason: "room" });
    const placed = addButton(grid(2, 2, [button("a", [0, 0, 1, 1])]), button("b"));
    expect(placed.ok && placed.page.buttons[1]).toMatchObject({ x: 1, y: 0 });
  });

  it("caps the elements and refuses to place buttons that do not fit the grid", () => {
    const many = Array.from({ length: MAX_ELEMENTS }, (_, i) => button(`b${i}`));
    expect(addIndicator(grid(12, 6, many), "i", "text", catalog)).toEqual({
      ok: false,
      reason: "count",
    });
    const crowded = grid(1, 1, [button("a"), button("b")]);
    expect(addIndicator(crowded, "i", "text", catalog)).toEqual({ ok: false, reason: "grid" });
  });

  it("duplicates an indicator into a free spot", () => {
    const page = added(addIndicator(grid(4, 1), "i", "text", catalog));
    const two = added(duplicateIndicator(page, "i", "j"));
    expect(two.indicators[1]).toMatchObject({ id: "j", x: 2, y: 0, w: 2 });
    expect(duplicateIndicator(two, "i", "k")).toEqual({ ok: false, reason: "room" });
  });

  it("restyles, growing to the new minimum only when there is room", () => {
    const page = added(addIndicator(grid(4, 2, [button("a", [2, 0, 1, 2])]), "i", "ring", catalog));
    const one = setRect(page, "i", { x: 0, y: 0, w: 1, h: 1 });
    expect(one).not.toBeNull();
    if (!one) return;
    expect(restyle(one, "i", "needle", catalog)?.indicators[0]).toMatchObject({ w: 2, h: 2 });
    const blocked = added(addIndicator(one, "j", "text", catalog));
    expect(restyle(blocked, "i", "needle", catalog)).toBeNull();
  });

  it("keeps the cells when properties are replaced", () => {
    const page = added(addIndicator(grid(4, 2), "i", "text", catalog));
    const edited = { ...page.indicators[0], label: "new", x: 3, w: 1 };
    expect(replaceIndicator(page, edited).indicators[0]).toMatchObject({
      label: "new",
      x: 0,
      w: 2,
    });
  });

  it("does not lose the placement of an edited button (regression)", () => {
    const page = grid(4, 2, [button("a", [2, 1, 2, 1])]);
    const next = replaceButton(page, 0, { id: "a", label: "Edited" });
    expect(next.buttons[0]).toEqual({ id: "a", label: "Edited", x: 2, y: 1, w: 2, h: 1 });
    const legacy = replaceButton(grid(4, 2, [button("a")]), 0, { id: "a", label: "Edited" });
    expect(legacy.buttons[0]).toEqual({ id: "a", label: "Edited" });
  });

  it("refuses a grid that would cut elements off", () => {
    const page = added(addIndicator(grid(6, 4), "i", "needle", catalog));
    expect(resizeGrid(page, 2, 4)).toBeNull();
    expect(resizeGrid(page, 3, 3)).toMatchObject({ columns: 3, rows: 3 });
  });

  it("does not move index buttons of a placed page when the columns change", () => {
    const page = added(addIndicator(grid(4, 3, [button("a"), button("b")]), "i", "text", catalog));
    const mixed = { ...page, buttons: [button("a"), button("b")] };
    expect(resizeGrid(mixed, 6, 3)?.buttons[1]).toMatchObject({ x: 1, y: 0 });
    expect(resizeGrid({ ...mixed, indicators: page.indicators }, 1, 3)).toBeNull();
  });

  it("keeps the index rules on legacy pages", () => {
    const page = grid(3, 2, [button("a"), button("b"), button("c")]);
    expect(resizeGrid(page, 1, 2)).toBeNull();
    const next = resizeGrid(page, 1, 3);
    expect(next).toMatchObject({ columns: 1, rows: 3 });
    expect(next?.buttons[0].x).toBeUndefined();
  });
});
