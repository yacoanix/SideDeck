/** Pure grid placement of a page: buttons and indicators share the cells.
 * Mirrors the layout rules of `src-tauri/src/config.rs`. Every function returns a new page (or
 * `null` when the change is not possible) and never mutates its argument. */

import type { Button, Indicator, IndicatorStyle, Page, SensorInfo } from "../api/config";
import { DEFAULT_SIZE, MIN_SIZE, type Size, newIndicator, withStyle } from "./indicator";

export const MAX_ELEMENTS = 64;

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export type ElementKind = "button" | "indicator";

export interface Element {
  id: string;
  kind: ElementKind;
  rect: Rect;
  min: Size;
}

const BUTTON_MIN: Size = { w: 1, h: 1 };

/** Whether the page uses the editable layout; otherwise its buttons are index-based. */
export function usesPlacement(page: Page): boolean {
  return page.indicators.length > 0 || page.buttons.some((b) => b.x != null);
}

/** Cells of the button at `index`: its own, or the next cell by index. */
export function buttonRect(button: Button, index: number, columns: number): Rect {
  const { x, y, w, h } = button;
  if (x != null && y != null && w != null && h != null) return { x, y, w, h };
  return { x: index % columns, y: Math.floor(index / columns), w: 1, h: 1 };
}

const rectOf = ({ x, y, w, h }: Rect): Rect => ({ x, y, w, h });

export function elements(page: Page): Element[] {
  return [
    ...page.buttons.map<Element>((b, i) => ({
      id: b.id,
      kind: "button",
      rect: buttonRect(b, i, page.columns),
      min: BUTTON_MIN,
    })),
    ...page.indicators.map<Element>((i) => ({
      id: i.id,
      kind: "indicator",
      rect: rectOf(i),
      min: MIN_SIZE[i.style],
    })),
  ];
}

export function overlaps(a: Rect, b: Rect): boolean {
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}

export function inGrid(r: Rect, columns: number, rows: number): boolean {
  return r.w >= 1 && r.h >= 1 && r.x >= 0 && r.y >= 0 && r.x + r.w <= columns && r.y + r.h <= rows;
}

/** Whether `rect` is inside the grid and free (ignoring the element `ignoreId`). */
export function fits(page: Page, rect: Rect, ignoreId?: string): boolean {
  return (
    inGrid(rect, page.columns, page.rows) &&
    !elements(page).some((e) => e.id !== ignoreId && overlaps(rect, e.rect))
  );
}

/** First free spot for a `size` element, row by row. */
export function firstFit(page: Page, size: Size): Rect | null {
  for (let y = 0; y + size.h <= page.rows; y++) {
    for (let x = 0; x + size.w <= page.columns; x++) {
      const rect = { x, y, ...size };
      if (fits(page, rect)) return rect;
    }
  }
  return null;
}

/** Gives every button an explicit placement. */
export function materialize(page: Page): Page {
  return {
    ...page,
    buttons: page.buttons.map((b, i) => ({ ...b, ...buttonRect(b, i, page.columns) })),
  };
}

/** Moves or resizes an element; `null` if it would leave the grid, overlap or get too small. */
export function setRect(page: Page, id: string, rect: Rect): Page | null {
  const element = elements(page).find((e) => e.id === id);
  if (!element || rect.w < element.min.w || rect.h < element.min.h) return null;
  if (!fits(page, rect, id)) return null;
  const full = materialize(page);
  return element.kind === "button"
    ? { ...full, buttons: full.buttons.map((b) => (b.id === id ? { ...b, ...rect } : b)) }
    : { ...full, indicators: full.indicators.map((i) => (i.id === id ? { ...i, ...rect } : i)) };
}

export function removeElement(page: Page, id: string): Page {
  const full = materialize(page);
  return {
    ...full,
    buttons: full.buttons.filter((b) => b.id !== id),
    indicators: full.indicators.filter((i) => i.id !== id),
  };
}

export type AddResult = { ok: true; page: Page } | { ok: false; reason: "room" | "count" | "grid" };

/** Whether the page can get another element, converting it to placed layout. */
function prepare(page: Page): AddResult {
  if (page.buttons.length + page.indicators.length >= MAX_ELEMENTS) {
    return { ok: false, reason: "count" };
  }
  const full = materialize(page);
  // An index-based page may hold more buttons than cells; the PC refuses that once placed.
  const outside = full.buttons.some(
    (b, i) => !inGrid(buttonRect(b, i, full.columns), full.columns, full.rows),
  );
  return outside ? { ok: false, reason: "grid" } : { ok: true, page: full };
}

export function addButton(page: Page, button: Button): AddResult {
  const ready = prepare(page);
  if (!ready.ok) return ready;
  const spot = firstFit(ready.page, BUTTON_MIN);
  if (!spot) return { ok: false, reason: "room" };
  return {
    ok: true,
    page: { ...ready.page, buttons: [...ready.page.buttons, { ...button, ...spot }] },
  };
}

/** Adds an indicator at its default size, or at its smallest if only that fits. */
export function addIndicator(
  page: Page,
  id: string,
  style: IndicatorStyle,
  catalog: readonly SensorInfo[],
): AddResult {
  const ready = prepare(page);
  if (!ready.ok) return ready;
  const indicator = newIndicator(id, style, catalog);
  const spot = firstFit(ready.page, DEFAULT_SIZE[style]) ?? firstFit(ready.page, MIN_SIZE[style]);
  if (!indicator || !spot) return { ok: false, reason: "room" };
  return {
    ok: true,
    page: { ...ready.page, indicators: [...ready.page.indicators, { ...indicator, ...spot }] },
  };
}

export function duplicateIndicator(page: Page, id: string, newId: string): AddResult {
  const ready = prepare(page);
  if (!ready.ok) return ready;
  const source = ready.page.indicators.find((i) => i.id === id);
  const spot = source && firstFit(ready.page, { w: source.w, h: source.h });
  if (!source || !spot) return { ok: false, reason: "room" };
  const copy: Indicator = { ...source, id: newId, ...spot };
  return { ok: true, page: { ...ready.page, indicators: [...ready.page.indicators, copy] } };
}

/** Changes the style of an indicator, growing it to the new minimum size if there is space. */
export function restyle(
  page: Page,
  id: string,
  style: IndicatorStyle,
  catalog: readonly SensorInfo[],
): Page | null {
  const current = page.indicators.find((i) => i.id === id);
  if (!current) return null;
  const next = withStyle(current, style, catalog);
  if (!next) return null;
  const min = MIN_SIZE[style];
  const rect = {
    x: current.x,
    y: current.y,
    w: Math.max(current.w, min.w),
    h: Math.max(current.h, min.h),
  };
  if (!fits(page, rect, id)) return null;
  const full = materialize(page);
  return {
    ...full,
    indicators: full.indicators.map((i) => (i.id === id ? { ...next, ...rect } : i)),
  };
}

/** Replaces the properties of an indicator; its cells stay as they are on the page. */
export function replaceIndicator(page: Page, next: Indicator): Page {
  return {
    ...page,
    indicators: page.indicators.map((i) => (i.id === next.id ? { ...next, ...rectOf(i) } : i)),
  };
}

/** Puts an edited button in the slot of the old one, keeping where it sits now. */
export function replaceButton(page: Page, index: number, edited: Button): Page {
  const old = page.buttons[index];
  if (!old) return { ...page, buttons: [...page.buttons, edited] };
  const next: Button = { ...edited };
  if (old.x != null) Object.assign(next, { x: old.x, y: old.y, w: old.w, h: old.h });
  return { ...page, buttons: page.buttons.map((b, i) => (i === index ? next : b)) };
}

/** The page with another grid size, or `null` if something would be cut off. */
export function resizeGrid(page: Page, columns: number, rows: number): Page | null {
  if (!usesPlacement(page)) {
    return columns * rows < page.buttons.length ? null : { ...page, columns, rows };
  }
  // Materialize first, so buttons placed by index do not move when the column count changes.
  const full = materialize(page);
  return elements(full).every((e) => inGrid(e.rect, columns, rows))
    ? { ...full, columns, rows }
    : null;
}
