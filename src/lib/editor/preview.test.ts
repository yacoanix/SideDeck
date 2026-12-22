import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { scopePanelCss } from "./preview";

const css = readFileSync(new URL("../../../panel/panel.css", import.meta.url), "utf8");

describe("panel stylesheet in the preview", () => {
  it("moves the document rules to the shadow host", () => {
    for (const source of [css.replace(/\r\n/g, "\n"), css.replace(/\r?\n/g, "\r\n")]) {
      const scoped = scopePanelCss(source);
      expect(scoped).not.toMatch(/:root\b|^html,/m);
      expect(scoped).toContain(':host([data-theme="terminal"])');
      expect(scoped).toMatch(/^:host \{\r?\n {2}margin: 0;/m);
    }
  });
});
