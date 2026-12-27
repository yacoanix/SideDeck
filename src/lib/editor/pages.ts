/** Operations on the whole tree of pages (folders included), by id. */

import type { Button, Page } from "../api/config";
import { type Rect, placeButton, replaceButton } from "./layout";
import { collectPages } from "./model";

/** The pages as they may be stored: a link to a page that no longer exists is left out (the PC
 * would refuse the whole config). The button keeps it in the editor until fixed. */
export function publishable(pages: readonly Page[]): Page[] {
  const ids = new Set(collectPages(pages).map((p) => p.id));
  const clean = (list: readonly Page[]): Page[] =>
    list.map((page) => ({
      ...page,
      buttons: page.buttons.map((button) => {
        const action = button.action;
        if (action?.kind === "openPage" && !ids.has(action.pageId)) {
          const rest = { ...button };
          delete rest.action;
          delete rest.confirm;
          return rest;
        }
        if (action?.kind === "folder") {
          return { ...button, action: { ...action, pages: clean(action.pages) } };
        }
        return button;
      }),
    }));
  return clean(pages);
}

/** The list that holds the page matching `match`, and its index, searching folders too. */
function find(pages: Page[], match: (page: Page) => boolean): { list: Page[]; at: number } | null {
  for (const [at, page] of pages.entries()) {
    if (match(page)) return { list: pages, at };
    for (const { action } of page.buttons) {
      if (action?.kind !== "folder") continue;
      const inside = find(action.pages, match);
      if (inside) return inside;
    }
  }
  return null;
}

/** Replaces the button with the same id wherever it is. It keeps its cells, and a folder keeps
 * the pages it has now (they are edited in place). `false` when there is no such button. */
export function applyButton(pages: Page[], edited: Button): boolean {
  const found = find(pages, (p) => p.buttons.some((b) => b.id === edited.id));
  if (!found) return false;
  const page = found.list[found.at];
  const index = page.buttons.findIndex((b) => b.id === edited.id);
  const old = page.buttons[index].action;
  const next =
    old?.kind === "folder" && edited.action?.kind === "folder"
      ? { ...edited, action: old }
      : edited;
  found.list[found.at] = replaceButton(page, index, next);
  return true;
}

/** Adds a new button to the page with that id, at `cell` when it is free. */
export function placeNewButton(
  pages: Page[],
  pageId: string,
  button: Button,
  cell: Pick<Rect, "x" | "y">,
): boolean {
  const found = find(pages, (p) => p.id === pageId);
  if (!found) return false;
  const result = placeButton(found.list[found.at], button, cell);
  if (result.ok) found.list[found.at] = result.page;
  return result.ok;
}
