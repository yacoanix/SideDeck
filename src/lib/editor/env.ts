/** What the page editors (folder ones included) need from the window, passed by context. */

import type { SensorInfo, Theme } from "../api/config";

export interface EditorEnv {
  readonly catalog: SensorInfo[];
  readonly theme: Theme;
}

export const EDITOR_ENV = Symbol("editor-env");
