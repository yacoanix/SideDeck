import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Theme = "terminal" | "dark";
export type MediaKey =
  "playPause" | "next" | "previous" | "stop" | "volumeUp" | "volumeDown" | "mute";
export type MicMode = "toggle" | "mute" | "unmute";

export type Action =
  | { kind: "launch"; target: string; args: string[]; cwd?: string | null }
  | { kind: "keys"; combo: string[] }
  | { kind: "media"; key: MediaKey }
  | { kind: "micMute"; mode: MicMode }
  | { kind: "folder"; pages: Page[] }
  | { kind: "openPage"; pageId: string };

export type ActionKind = Action["kind"];

export interface Button {
  id: string;
  label: string;
  icon?: string | null;
  color?: string | null;
  action?: Action | null;
}

export interface Page {
  id: string;
  name: string;
  columns: number;
  rows: number;
  buttons: Button[];
}

export interface SensorsConfig {
  lhmEnabled: boolean;
  lhmPort: number;
  afterburnerEnabled: boolean;
  rtssEnabled: boolean;
}

export interface Config {
  port: number;
  lanEnabled: boolean;
  lanPort: number;
  discovery: boolean;
  adbAutoReverse: boolean;
  adbAutoOpen: boolean;
  theme: Theme;
  sensors: SensorsConfig;
  pages: Page[];
}

export interface DeviceInfo {
  id: string;
  name: string;
  createdAt: number;
  lastSeen: number;
}

export interface KeyCheck {
  valid: boolean;
  invalid: string[];
}

/** The config currently in force on the PC. */
export function getConfig(): Promise<Config> {
  return invoke<Config>("get_config");
}

/** Validates on the PC, stores atomically and pushes the layout to connected panels. */
export function saveConfig(config: Config): Promise<Config> {
  return invoke<Config>("save_config", { config });
}

/** Turns the Wi-Fi mode (TLS on Private networks) and its discovery on or off. Takes effect at once. */
export function setLan(enabled: boolean, discovery: boolean): Promise<Config> {
  return invoke<Config>("set_lan", { enabled, discovery });
}

export function listDevices(): Promise<DeviceInfo[]> {
  return invoke<DeviceInfo[]>("list_devices");
}

/** Revokes a paired device; resolves to whether it existed. */
export function revokeDevice(id: string): Promise<boolean> {
  return invoke<boolean>("revoke_device", { id });
}

/** Key names the PC accepts in a combo. */
export function keyNames(): Promise<string[]> {
  return invoke<string[]>("key_names");
}

/** Checks a combo against the same table the executor uses. */
export function validateKeys(combo: string[]): Promise<KeyCheck> {
  return invoke<KeyCheck>("validate_keys", { combo });
}

export function getAutostart(): Promise<boolean> {
  return invoke<boolean>("get_autostart");
}

export function setAutostart(enabled: boolean): Promise<boolean> {
  return invoke<boolean>("set_autostart", { enabled });
}

/** Whether the tray asked for a pairing code while the window was closed (read once). */
export function takePairingRequest(): Promise<boolean> {
  return invoke<boolean>("take_pairing_request");
}

/** Opens the native file or folder dialog; resolves to the chosen path or null. */
export function pickPath(folder: boolean): Promise<string | null> {
  return invoke<string | null>("pick_path", { folder });
}

/** Runs `handler` when the tray asks for a pairing code. Returns the unsubscribe function. */
export async function onPairingRequested(handler: () => void): Promise<() => void> {
  return listen("pairing-requested", handler);
}

/** Runs `handler` when the autostart setting changes from the tray menu. */
export async function onAutostartChanged(handler: (enabled: boolean) => void): Promise<() => void> {
  return listen<boolean>("autostart-changed", (event) => handler(event.payload));
}
