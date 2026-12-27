/** Pure logic of an indicator: defaults, which fields a style takes and validation.
 * Mirrors `src-tauri/src/layout.rs`; the PC is still the authority. */

import type {
  Indicator,
  IndicatorStyle,
  LoadMode,
  SensorGroup,
  SensorId,
  SensorInfo,
  SensorKind,
  Theme,
} from "../api/config";
import type { MessageKey } from "../i18n";

export const INDICATOR_STYLES: readonly IndicatorStyle[] = [
  "needle",
  "ring",
  "leds",
  "number",
  "text",
  "bar",
  "graph",
  "cores",
  "limits",
];

export const LOAD_MODES: readonly LoadMode[] = ["bar", "arc", "mini"];

export const SENSOR_GROUPS: readonly SensorGroup[] = ["gpu", "cpu", "memory", "fps", "system"];

export const INDICATOR_LIMITS = { label: 24, unit: 6, rangeBound: 1e9 } as const;

/**
 * What an element without a colour of its own is drawn with in each panel theme (`--solid`, else
 * `--accent`, in `panel/`): shown by the "theme accent" swatch, which is not the editor's accent.
 */
export const THEME_ACCENTS: Readonly<Record<Theme, string>> = {
  dark: "#ff9f1a",
  sport: "#d9261c",
  classic: "#8f4420",
  classicDay: "#c0542a",
  aviation: "#b9bab3",
  hifi: "#e59a3a",
  racing: "#ffb000",
  scope: "#ffa51c",
  crt: "#35dcff",
};

/** Element colours offered besides the theme accent. */
export const SWATCHES: readonly string[] = ["#4ac2ff", "#30a46c", "#e5484d", "#c084fc", "#ffd24a"];

export interface Size {
  w: number;
  h: number;
}

/** Smallest size in cells at which each style is readable (`IndicatorStyle::min_size`). */
export const MIN_SIZE: Record<IndicatorStyle, Size> = {
  needle: { w: 2, h: 2 },
  ring: { w: 1, h: 1 },
  number: { w: 1, h: 1 },
  text: { w: 1, h: 1 },
  bar: { w: 1, h: 1 },
  leds: { w: 2, h: 1 },
  graph: { w: 2, h: 1 },
  cores: { w: 2, h: 1 },
  limits: { w: 2, h: 1 },
};

/** Size a new indicator gets when there is room for it. */
export const DEFAULT_SIZE: Record<IndicatorStyle, Size> = {
  needle: { w: 3, h: 3 },
  ring: { w: 2, h: 2 },
  leds: { w: 3, h: 1 },
  number: { w: 2, h: 2 },
  text: { w: 2, h: 1 },
  bar: { w: 4, h: 1 },
  graph: { w: 3, h: 2 },
  cores: { w: 6, h: 1 },
  limits: { w: 4, h: 1 },
};

const DEFAULT_SENSOR: Record<IndicatorStyle, SensorId> = {
  needle: "gpu.temp",
  ring: "gpu.temp",
  leds: "cpu.load",
  number: "fps",
  text: "gpu.clock",
  bar: "ram",
  graph: "gpu.load",
  cores: "cpu.cores",
  limits: "gpu.limits",
};

export function sensorKindOf(style: IndicatorStyle): SensorKind {
  if (style === "cores") return "multi";
  if (style === "limits") return "flags";
  return "num";
}

export const takesOrientation = (s: IndicatorStyle) => s === "bar" || s === "leds";
export const takesLoad = (s: IndicatorStyle) => s === "needle";
export const takesSecondary = (s: IndicatorStyle) => s === "number" || s === "text";
export const takesSubtitle = (s: IndicatorStyle) =>
  s === "number" || s === "text" || s === "needle";
/** The limit badges have no scale: no unit, range or zones to edit. */
export const takesRange = (s: IndicatorStyle) => s !== "limits";

export function findSensor(catalog: readonly SensorInfo[], id: SensorId): SensorInfo | undefined {
  return catalog.find((s) => s.id === id);
}

export function sensorsOfKind(catalog: readonly SensorInfo[], kind: SensorKind): SensorInfo[] {
  return catalog.filter((s) => s.kind === kind);
}

/** Short on-screen label suggested for a sensor (user data, so it is not translated). */
const SHORT_LABEL: Record<SensorId, string> = {
  "gpu.temp": "GPU",
  "gpu.load": "GPU %",
  "gpu.clock": "GPU MHz",
  "gpu.memclock": "MEM MHz",
  "gpu.power": "GPU W",
  "gpu.fan": "FAN",
  "gpu.fanrpm": "FAN rpm",
  "gpu.vram": "VRAM",
  "gpu.limits": "GPU limits",
  "gpu.name": "GPU",
  "gpu.hot": "HOTSPOT",
  "gpu.memtemp": "MEM °C",
  "cpu.temp": "CPU",
  "cpu.load": "CPU %",
  "cpu.clock": "CPU MHz",
  "cpu.power": "CPU W",
  "cpu.cores": "CPU cores",
  "cpu.cores.temp": "CORE °C",
  "cpu.cores.clock": "CORE MHz",
  "cpu.name": "CPU",
  "cpu.pkg": "PKG °C",
  "cpu.ccdp": "CCD W",
  ram: "RAM",
  fps: "FPS",
  "fps.app": "APP",
  "fps.avg": "AVG",
  "fps.low": "1% low",
  "fps.low01": "0.1% low",
  "fps.ft": "FRAMETIME",
  "sys.dr": "DISK R",
  "sys.dw": "DISK W",
  "sys.free": "DISK free",
  "sys.disks": "DISKS",
  "sys.nd": "NET down",
  "sys.nu": "NET up",
  "sys.up": "UPTIME",
  "sys.clock": "CLOCK",
};

export const shortLabel = (id: SensorId): string => SHORT_LABEL[id];

const ZONES: Partial<Record<SensorId, { warnFrom?: number; redFrom?: number }>> = {
  "gpu.temp": { redFrom: 85 },
  "cpu.temp": { redFrom: 90 },
  "cpu.load": { warnFrom: 70, redFrom: 90 },
  "cpu.cores": { warnFrom: 70, redFrom: 90 },
};

const loadSensorFor = (sensor: SensorId): SensorId =>
  sensor.startsWith("cpu") ? "cpu.load" : "gpu.load";

/** Takes sensor, unit, range and default zones from the catalogue. The label follows the sensor
 * only while it is still the suggested one (or empty). */
export function withSensor(indicator: Indicator, info: SensorInfo): Indicator {
  const automatic = indicator.label === "" || indicator.label === shortLabel(indicator.sensor);
  const zones = ZONES[info.id] ?? {};
  const inRange = (v: number | undefined) =>
    v !== undefined && v >= info.min && v <= info.max ? v : null;
  return {
    ...indicator,
    sensor: info.id,
    label: automatic ? shortLabel(info.id) : indicator.label,
    unit: info.unit,
    min: info.min,
    max: info.max,
    warnFrom: inRange(zones.warnFrom),
    redFrom: inRange(zones.redFrom),
  };
}

/** Clears the options the style does not take and fills the ones it needs. */
export function normalizeIndicator(indicator: Indicator): Indicator {
  const { style } = indicator;
  return {
    ...indicator,
    orientation: takesOrientation(style) ? (indicator.orientation ?? "horizontal") : null,
    load: takesLoad(style) ? (indicator.load ?? null) : null,
    secondary: takesSecondary(style) ? (indicator.secondary ?? null) : null,
    subtitle: takesSubtitle(style) ? (indicator.subtitle ?? null) : null,
    warnFrom: takesRange(style) ? (indicator.warnFrom ?? null) : null,
    redFrom: takesRange(style) ? (indicator.redFrom ?? null) : null,
  };
}

/** A new indicator of `style` (position and size are set by the caller). */
export function newIndicator(
  id: string,
  style: IndicatorStyle,
  catalog: readonly SensorInfo[],
): Indicator | null {
  const info =
    findSensor(catalog, DEFAULT_SENSOR[style]) ?? sensorsOfKind(catalog, sensorKindOf(style))[0];
  if (!info) return null;
  const blank: Indicator = {
    id,
    style,
    x: 0,
    y: 0,
    ...DEFAULT_SIZE[style],
    sensor: info.id,
    label: "",
    unit: "",
    min: 0,
    max: 100,
    color: null,
    load: takesLoad(style) ? { mode: "bar", sensor: loadSensorFor(info.id) } : null,
  };
  return normalizeIndicator(withSensor(blank, info));
}

/** The same indicator drawn another way; the sensor changes only if the style cannot draw it. */
export function withStyle(
  indicator: Indicator,
  style: IndicatorStyle,
  catalog: readonly SensorInfo[],
): Indicator | null {
  let next: Indicator = { ...indicator, style };
  if (findSensor(catalog, indicator.sensor)?.kind !== sensorKindOf(style)) {
    const info =
      findSensor(catalog, DEFAULT_SENSOR[style]) ?? sensorsOfKind(catalog, sensorKindOf(style))[0];
    if (!info) return null;
    next = withSensor(next, info);
  }
  if (takesLoad(style) && !next.load) {
    next.load = { mode: "bar", sensor: loadSensorFor(next.sensor) };
  }
  return normalizeIndicator(next);
}

export type IndicatorField =
  | "size"
  | "sensor"
  | "range"
  | "warn"
  | "red"
  | "color"
  | "label"
  | "unit"
  | "load"
  | "secondary"
  | "subtitle";

export interface IndicatorIssue {
  field: IndicatorField;
  message: MessageKey;
}

const COLOR_RE = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;

/** Everything `Indicator::sanitize` would fix or refuse. */
export function indicatorIssues(i: Indicator, catalog: readonly SensorInfo[]): IndicatorIssue[] {
  const issues: IndicatorIssue[] = [];
  const add = (field: IndicatorField, message: MessageKey) => issues.push({ field, message });
  const kind = (id: SensorId) => findSensor(catalog, id)?.kind;

  const min = MIN_SIZE[i.style];
  if (i.w < min.w || i.h < min.h) add("size", "error.indicator.size");
  if (kind(i.sensor) !== sensorKindOf(i.style)) add("sensor", "error.indicator.sensor");

  if (!Number.isFinite(i.min) || !Number.isFinite(i.max) || i.min >= i.max) {
    add("range", "error.indicator.range");
  } else if (
    Math.abs(i.min) > INDICATOR_LIMITS.rangeBound ||
    Math.abs(i.max) > INDICATOR_LIMITS.rangeBound
  ) {
    add("range", "error.indicator.rangeLarge");
  }
  const inRange = (v: number) => Number.isFinite(v) && v >= i.min && v <= i.max;
  const warn = i.warnFrom ?? null;
  const red = i.redFrom ?? null;
  if (warn !== null && !inRange(warn)) add("warn", "error.indicator.zone");
  if (red !== null && !inRange(red)) add("red", "error.indicator.zone");
  if (warn !== null && red !== null && warn >= red) add("warn", "error.indicator.zoneOrder");

  if (i.color != null && !COLOR_RE.test(i.color)) add("color", "error.color.invalid");
  if (Array.from(i.label).length > INDICATOR_LIMITS.label) add("label", "error.label.long");
  if (Array.from(i.unit).length > INDICATOR_LIMITS.unit) add("unit", "error.indicator.unit");
  if (i.load && kind(i.load.sensor) !== "num") add("load", "error.indicator.sensor");
  if (i.secondary != null && kind(i.secondary) !== "num") {
    add("secondary", "error.indicator.sensor");
  }
  if (i.subtitle != null && kind(i.subtitle) !== "text") {
    add("subtitle", "error.indicator.sensor");
  }
  return issues;
}
