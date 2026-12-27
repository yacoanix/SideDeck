import { readFileSync } from "node:fs";
import vm from "node:vm";
import { describe, expect, it } from "vitest";
import { THEMES } from "../api/config";

/* Dial geometry of the themes (panel/faces.js): angles, ticks and zones follow the data. */

interface Zone {
  cls: string;
  from: number;
  to: number;
}
interface Plan {
  angleAt(v: number): number;
  labels: { value: number; angle: number; hot: boolean }[];
  major: number[];
  minor: number[];
  zones: Zone[];
}
interface Data {
  min: number;
  max: number;
  warnFrom?: number | null;
  redFrom?: number | null;
}
interface Faces {
  THEMES: string[];
  themeName(name: unknown): string;
  face(theme: string): object | null;
  plan(e: Data, theme: string): Plan;
  fontOf(theme: string): string | null;
  strokes(font: string, text: string): { d: string; width: number };
}

const sandbox: Record<string, unknown> = {};
sandbox.window = sandbox;
for (const file of ["core.js", "faces.js"]) {
  const source = readFileSync(new URL(`../../../panel/${file}`, import.meta.url), "utf8");
  vm.runInNewContext(source, sandbox, { filename: file });
}
const faces = sandbox.SDFaces as Faces;

// Values cross the vm realm: compare plain copies.
const plan = (data: Data, theme: string) => faces.plan(data, theme);
const values = (p: Plan) => Array.from(p.labels, (l) => l.value);
const zones = (p: Plan) =>
  Array.from(p.zones, (z) => [z.cls, Math.round(z.from), Math.round(z.to)]);

describe("theme names", () => {
  it("matches the editor list and falls back to dark", () => {
    expect(Array.from(faces.THEMES)).toEqual([...THEMES]);
    for (const name of ["terminal", "nope", undefined, 3]) {
      expect(faces.themeName(name)).toBe("dark");
    }
    expect(faces.themeName("classicDay")).toBe("classicDay");
  });

  it("gives every theme but dark a face", () => {
    for (const theme of THEMES) {
      expect(faces.face(theme) === null).toBe(theme === "dark");
    }
  });
});

describe("stroke figures", () => {
  it("belong to the tube themes only", () => {
    expect(THEMES.filter((t) => faces.fontOf(t) !== null)).toEqual(["scope", "crt"]);
  });

  it("draw every character a number can read as, side by side", () => {
    for (const font of ["round", "angular"]) {
      for (const c of "0123456789.:-/") {
        expect(faces.strokes(font, c).d, font + c).toMatch(/^M/);
      }
      const one = faces.strokes(font, "8").width;
      const two = faces.strokes(font, "88").width;
      expect(two).toBeGreaterThan(2 * one);
      expect(faces.strokes(font, "")).toEqual({ d: "", width: 0 });
      // A dot takes less room than a digit, and a missing value still shows.
      expect(faces.strokes(font, "1.5").width).toBeLessThan(faces.strokes(font, "105").width);
      expect(faces.strokes(font, "--").d).not.toBe("");
    }
  });

  it("moves only the horizontal coordinates of a later digit", () => {
    // "7" is M0 2H40V68 in the angular font; the second one starts 58 units to the right.
    expect(faces.strokes("angular", "77").d).toBe("M0 2 H40 V68 M58 2 H98 V68 ");
  });
});

describe("dial plan", () => {
  it("sweeps 270 degrees over the indicator's own range and clamps", () => {
    const p = plan({ min: 20, max: 120 }, "sport");
    expect([p.angleAt(20), p.angleAt(70), p.angleAt(120), p.angleAt(500), p.angleAt(-5)]).toEqual([
      135, 270, 405, 405, 135,
    ]);
  });

  it("uses a narrow arc for the VU meter", () => {
    const p = plan({ min: 0, max: 100 }, "hifi");
    expect([p.angleAt(0), p.angleAt(100)]).toEqual([232, 308]);
  });

  it("labels round steps of any range", () => {
    expect(values(plan({ min: 0, max: 100 }, "sport"))).toEqual([0, 20, 40, 60, 80, 100]);
    expect(values(plan({ min: 0, max: 110 }, "sport"))).toEqual([0, 20, 40, 60, 80, 100]);
    expect(values(plan({ min: 0, max: 3000 }, "classic"))).toEqual([
      0, 500, 1000, 1500, 2000, 2500, 3000,
    ]);
    expect(values(plan({ min: -20, max: 20 }, "aviation"))).toEqual([-20, -10, 0, 10, 20]);
    const huge = plan({ min: 0, max: 1e9 }, "sport");
    expect(huge.minor.length).toBeLessThanOrEqual(121);
  });

  it("places warning and red zones from the data, and marks the red numbers", () => {
    const p = plan({ min: 0, max: 200, warnFrom: 100, redFrom: 150 }, "sport");
    expect(zones(p)).toEqual([
      ["zw", 270, 338],
      ["zr", 338, 405],
    ]);
    expect(
      Array.from(
        p.labels.filter((l) => l.hot),
        (l) => l.value,
      ),
    ).toEqual([150, 200]);
    expect(zones(plan({ min: 0, max: 100 }, "sport"))).toEqual([]);
  });

  it("adds the aviation green and amber arcs", () => {
    expect(zones(plan({ min: 0, max: 100, redFrom: 85 }, "aviation"))).toEqual([
      ["zg", 216, 324],
      ["zw", 324, 365],
      ["zr", 365, 405],
    ]);
    expect(zones(plan({ min: 0, max: 100, warnFrom: 50 }, "aviation"))).toEqual([
      ["zg", 216, 270],
      ["zw", 270, 405],
    ]);
    expect(zones(plan({ min: 0, max: 100 }, "aviation"))).toEqual([]);
  });
});
