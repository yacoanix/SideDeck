import { describe, expect, it } from "vitest";
import type { Indicator, IndicatorStyle } from "../api/config";
import {
  INDICATOR_STYLES,
  MIN_SIZE,
  findSensor,
  indicatorIssues,
  newIndicator,
  normalizeIndicator,
  sensorKindOf,
  sensorsOfKind,
  withSensor,
  withStyle,
} from "./indicator";
import { CATALOG } from "./testdata";

const make = (style: IndicatorStyle): Indicator => {
  const i = newIndicator("i", style, CATALOG);
  if (!i) throw new Error(style);
  return i;
};
const fields = (i: Indicator) => indicatorIssues(i, CATALOG).map((x) => x.field);

describe("indicators", () => {
  it("creates a valid indicator of every style", () => {
    for (const style of INDICATOR_STYLES) {
      const i = make(style);
      expect(indicatorIssues(i, CATALOG), style).toEqual([]);
      expect(findSensor(CATALOG, i.sensor)?.kind).toBe(sensorKindOf(style));
    }
  });

  it("starts a needle with the side bar and the matching load", () => {
    expect(make("needle").load).toEqual({ mode: "bar", sensor: "gpu.load" });
    expect(make("needle").redFrom).toBe(85);
  });

  it("offers only sensors of the kind a style draws", () => {
    expect(sensorsOfKind(CATALOG, sensorKindOf("cores")).map((s) => s.id)).toEqual(["cpu.cores"]);
    expect(sensorsOfKind(CATALOG, "flags").map((s) => s.id)).toEqual(["gpu.limits"]);
  });

  it("clears the options a style does not take", () => {
    const all: Indicator = {
      ...make("needle"),
      orientation: "vertical",
      secondary: "fps",
      subtitle: "gpu.name",
    };
    const bar = normalizeIndicator({ ...all, style: "bar" });
    expect(bar).toMatchObject({
      orientation: "vertical",
      load: null,
      secondary: null,
      subtitle: null,
    });
    const number = normalizeIndicator({ ...all, style: "number" });
    expect(number).toMatchObject({ orientation: null, load: null, secondary: "fps" });
    expect(normalizeIndicator(all)).toMatchObject({ orientation: null, secondary: null });
    expect(normalizeIndicator({ ...all, style: "limits" })).toMatchObject({ redFrom: null });
  });

  it("changes sensor only when the new style cannot draw it", () => {
    const needle = make("needle");
    expect(withStyle(needle, "ring", CATALOG)).toMatchObject({ sensor: "gpu.temp", load: null });
    expect(withStyle(needle, "cores", CATALOG)).toMatchObject({ sensor: "cpu.cores", unit: "%" });
    expect(withStyle(make("cores"), "needle", CATALOG)?.load).not.toBeNull();
  });

  it("follows the sensor with the label only while it is the suggested one", () => {
    const info = findSensor(CATALOG, "cpu.temp");
    if (!info) throw new Error("catalog");
    expect(withSensor(make("ring"), info).label).toBe("CPU");
    expect(withSensor({ ...make("ring"), label: "Mine" }, info).label).toBe("Mine");
  });

  it("mirrors the checks of the PC", () => {
    const base = make("needle");
    expect(fields({ ...base, w: 1 })).toContain("size");
    expect(fields({ ...base, sensor: "cpu.cores" })).toContain("sensor");
    expect(fields({ ...base, min: 100 })).toContain("range");
    expect(fields({ ...base, max: Number.NaN })).toContain("range");
    expect(fields({ ...base, max: 2e9 })).toContain("range");
    expect(fields({ ...base, redFrom: 120 })).toEqual(["red"]);
    expect(fields({ ...base, warnFrom: 90, redFrom: 80 })).toEqual(["warn"]);
    expect(fields({ ...base, color: "orange" })).toEqual(["color"]);
    expect(fields({ ...base, label: "x".repeat(25) })).toEqual(["label"]);
    expect(fields({ ...base, unit: "1234567" })).toEqual(["unit"]);
    expect(fields({ ...base, load: { mode: "arc", sensor: "gpu.name" } })).toEqual(["load"]);
    expect(fields({ ...base, subtitle: "gpu.temp" })).toEqual(["subtitle"]);
    expect(fields({ ...make("text"), secondary: "gpu.name" })).toEqual(["secondary"]);
  });

  it("keeps the minimum sizes of the PC", () => {
    expect(MIN_SIZE.needle).toEqual({ w: 2, h: 2 });
    for (const style of ["leds", "graph", "cores", "limits"] as const) {
      expect(MIN_SIZE[style]).toEqual({ w: 2, h: 1 });
    }
    for (const style of ["ring", "number", "text", "bar"] as const) {
      expect(MIN_SIZE[style]).toEqual({ w: 1, h: 1 });
    }
  });
});
