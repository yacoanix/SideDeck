/** Deep copies of buttons and pages. Everything is cloned as it is, so fields and action kinds
 * added later travel with the copy; only ids, the links between the copied pages and the page
 * rule change. Pass plain objects (`$state.snapshot`). */

import type { Button, Page } from "../api/config";
import { LIMITS, charCount } from "./model";

export type NewId = (prefix: string) => string;

/** Gives every id in `pages` (folder pages included) a new one, in place. `openPage` links to a
 * page of this tree follow the copy; links elsewhere stay. */
function renumber(pages: Page[], newId: NewId): void {
  const pageIds = new Map<string, string>();
  const links: { pageId: string }[] = [];
  const walk = (list: Page[]) => {
    for (const page of list) {
      const id = newId("p");
      pageIds.set(page.id, id);
      page.id = id;
      for (const button of page.buttons) {
        button.id = newId("b");
        if (button.action?.kind === "folder") walk(button.action.pages);
        if (button.action?.kind === "openPage") links.push(button.action);
      }
      for (const indicator of page.indicators) indicator.id = newId("i");
    }
  };
  walk(pages);
  for (const link of links) link.pageId = pageIds.get(link.pageId) ?? link.pageId;
}

export function copyButton(button: Button, newId: NewId): Button {
  const copy = structuredClone(button);
  copy.id = newId("b");
  if (copy.action?.kind === "folder") renumber(copy.action.pages, newId);
  return copy;
}

/** A copy of a page named by `label`, shortening the original name until it fits. The page rule
 * is left out, so the two pages do not compete for the same programs. */
export function copyPage(page: Page, label: (name: string) => string, newId: NewId): Page {
  const copy = structuredClone(page);
  delete copy.autoShow;
  const chars = Array.from(copy.name);
  let name = label(copy.name).trim();
  while (charCount(name) > LIMITS.name && chars.length > 0) {
    chars.pop();
    name = label(chars.join("").trimEnd()).trim();
  }
  copy.name = name;
  renumber([copy], newId);
  return copy;
}
