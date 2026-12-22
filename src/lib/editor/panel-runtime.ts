/** Loads the tablet panel's own renderer (`panel/core.js`, `panel/indicators.js`) so the editor
 * preview is drawn by the same code as the tablet. Both files register a global. Browser only. */

import "../../../panel/core.js?panel";
import "../../../panel/indicators.js?panel";
import type { Indicator } from "../api/config";

export interface PanelContext {
  v: Record<string, unknown>;
  max: Record<string, number | null>;
  snap: boolean;
}

export interface PanelWidget {
  node: HTMLElement;
  update(ctx: PanelContext): void;
  push?(ctx: PanelContext): void;
}

interface PanelCore {
  STRINGS: Record<"en" | "es", Record<string, string>>;
  resolve(snapshot: unknown, now: Date): Omit<PanelContext, "snap">;
}

interface PanelIndicators {
  build(indicator: Indicator): PanelWidget;
  fitAll(widgets: PanelWidget[]): void;
  setStrings(strings: Record<string, string>): void;
}

const globals = window as unknown as { SDCore: PanelCore; SDInd: PanelIndicators };

export const panelCore = globals.SDCore;
export const panelIndicators = globals.SDInd;
