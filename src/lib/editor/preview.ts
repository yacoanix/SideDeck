/** Pure parts of the live preview: sample values and the panel stylesheet adaptation. */

import type { Indicator, Page } from "../api/config";

const gauge = (
  id: string,
  style: Indicator["style"],
  sensor: Indicator["sensor"],
  [x, y, w, h]: [number, number, number, number],
  label: string,
  extra: Partial<Indicator> = {},
): Indicator => ({ id, style, sensor, x, y, w, h, label, unit: "%", min: 0, max: 100, ...extra });

const dial = (id: string, x: number, part: "gpu" | "cpu") =>
  gauge(id, "needle", `${part}.temp`, [x, 0, 4, 4], part.toUpperCase(), {
    unit: "\u00b0C",
    redFrom: 85,
    load: { mode: "bar", sensor: `${part}.load` },
  });

const memory = (id: string, sensor: "ram" | "gpu.vram", x: number, label: string, max: number) =>
  gauge(id, "bar", sensor, [x, 4, 6, 2], label, { unit: "GB", max, orientation: "horizontal" });

/** The page the theme pictures draw, whatever the user's own pages hold: a few big gauges that
 * stay recognisable when small. */
export const THEME_SAMPLE: Page = {
  id: "theme-sample",
  name: "SideDeck",
  columns: 12,
  rows: 6,
  buttons: [],
  indicators: [
    dial("gpu", 0, "gpu"),
    gauge("fps", "number", "fps", [4, 0, 4, 4], "FPS", { unit: "FPS", max: 240 }),
    dial("cpu", 8, "cpu"),
    memory("ram", "ram", 0, "RAM", 32),
    memory("vram", "gpu.vram", 6, "VRAM", 12),
  ],
};

/** Size of the reference tablet screen (landscape), in CSS pixels. */
export const SCREEN = { width: 1340, height: 800 } as const;
/** Page padding and grid gap of the panel (0.8rem at 16px). */
export const PANEL_GAP = 12.8;
/** Height of the panel's bottom bar: 2.4rem plus its border. */
export const PANEL_NAV = 39.4;

/** Moves the panel's document-level rules to the shadow host of the preview. */
export function scopePanelCss(css: string): string {
  return (
    css
      // A theme's `body` rule is a host rule too: a shadow root has no body.
      .replace(/(\[data-theme\^?="[A-Za-z]+"\])(\s+body\b)?/g, ":host($1)")
      .replace(/:root\b/g, ":host")
      .replace(/^html,\s*\r?\nbody\b/m, ":host")
  );
}

/** A made-up reading in the shape the PC sends to the panel (display only). */
export function sampleSnapshot() {
  const cores = Array.from({ length: 16 }, (_, i) => ({
    load: 15 + ((i * 23) % 80),
    temp: 48 + ((i * 7) % 20),
    clock: 4200 + ((i * 113) % 600),
  }));
  return {
    gpu: {
      name: "GeForce RTX 4070",
      temp: 62,
      load: 78,
      coreClock: 2100,
      memClock: 10500,
      power: 210,
      vramUsed: 7578,
      vramTotal: 12288,
      fanPct: 58,
      fanRpm: 1450,
      limits: { power: true, temp: false, voltage: false, noLoad: false },
    },
    cpu: { name: "Ryzen 7 5800X", temp: 55, load: 34, clock: 4400, power: 80, cores },
    ram: { usedMb: 18637, totalMb: 32768 },
    fps: { value: 144, avg: 138, low: 96, app: "game.exe" },
    system: {
      diskRead: 120,
      diskWrite: 45,
      netDown: 230,
      netUp: 18,
      uptimeHours: 7,
      disks: [
        { system: true, freeGb: 420, totalGb: 1000 },
        { system: false, freeGb: 1200, totalGb: 2000 },
      ],
    },
  };
}

/** A gently moving history ending at `value`, for the sparkline. */
export function sampleHistory(value: number, min: number, max: number): number[] {
  const swing = (max - min) * 0.08;
  return Array.from({ length: 60 }, (_, i) =>
    Math.min(max, Math.max(min, value + swing * (Math.sin(i / 4) + Math.sin(i / 11) - 1) * 0.8)),
  );
}
