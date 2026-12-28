/** What the page editors (folder ones included) need from the window, passed by context. */

import type { SensorInfo, Theme } from "../api/config";
import type { ConfigStore } from "./config-store.svelte";

export interface EditorEnv {
  readonly catalog: SensorInfo[];
  readonly theme: Theme;
  readonly store: ConfigStore;
}

export const EDITOR_ENV = Symbol("editor-env");
