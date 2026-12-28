import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { THEMES } from "../api/config";
import { THEME_ACCENTS } from "./indicator";
import { scopePanelCss } from "./preview";

const read = (file: string) =>
  readFileSync(new URL(`../../../panel/${file}`, import.meta.url), "utf8");
const css = read("panel.css") + read("themes.css");

describe("panel stylesheet in the preview", () => {
  it("moves the document rules to the shadow host", () => {
    for (const source of [css.replace(/\r\n/g, "\n"), css.replace(/\r?\n/g, "\r\n")]) {
      const scoped = scopePanelCss(source);
      expect(scoped).not.toMatch(/:root\b|^html,| body\b/m);
      // Every theme selector hangs from the host.
      expect(scoped).not.toMatch(/(?<!:host\()\[data-theme/);
      expect(scoped).toMatch(/^:host \{\r?\n {2}margin: 0;/m);
    }
  });

  it("styles every theme but the plain dark one", () => {
    for (const theme of THEMES) {
      if (theme === "dark") continue;
      // "classic" and "classicDay" share a prefix selector.
      const name = theme.startsWith("classic") ? '^="classic' : `="${theme}`;
      expect(css).toContain(`[data-theme${name}"]`);
    }
  });
});

describe("theme accent swatch", () => {
  /** The declarations of the block whose selector is exactly `selector`. */
  const block = (selector: string) =>
    css
      .replace(/\r\n/g, "\n")
      .split("}")
      .filter((chunk) => chunk.split("{")[0].trim().split("\n").pop() === selector)
      .join("");

  it("shows what each panel theme draws by default", () => {
    for (const theme of THEMES) {
      const selectors = theme === "dark" ? [":root"] : [`[data-theme="${theme}"]`];
      if (theme.startsWith("classic")) selectors.unshift('[data-theme^="classic"]');
      const rules = selectors.map(block).join("");
      const last = (name: string) =>
        [...rules.matchAll(new RegExp(`--${name}: (#[0-9a-f]{6});`, "g"))].pop()?.[1];
      expect([theme, THEME_ACCENTS[theme]]).toEqual([theme, last("solid") ?? last("accent")]);
    }
  });
});
