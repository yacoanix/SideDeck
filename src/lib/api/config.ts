import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** Looks of the tablet panel, in the order the settings list them. Mirrors the Rust `Theme`. */
export const THEMES = [
  "dark",
  "sport",
  "classic",
  "classicDay",
  "aviation",
  "hifi",
  "racing",
  "scope",
  "crt",
] as const;
export type Theme = (typeof THEMES)[number];
/** How the panel animates value changes (display only). */
export type Animation = "continuous" | "smooth" | "off";
export type MediaKey =
  "playPause" | "next" | "previous" | "stop" | "volumeUp" | "volumeDown" | "mute";
export type MicMode = "toggle" | "mute" | "unmute";
export type SystemCommand = "lock" | "sleep" | "displayOff" | "restart" | "shutdown";

/** An output device as the config keeps it: its Windows endpoint id and name. */
export interface AudioDevice {
  id: string;
  name: string;
}

/** One step of a macro. Mirrors `src-tauri/src/actions/macros.rs`. */
export type MacroStep =
  | { kind: "launch"; target: string; args: string[]; cwd?: string | null }
  | { kind: "keys"; combo: string[] }
  | { kind: "text"; text: string }
  | { kind: "media"; key: MediaKey }
  | { kind: "micMute"; mode: MicMode }
  | { kind: "volume"; level: number }
  | { kind: "audioOutput"; devices: AudioDevice[] }
  | { kind: "delay"; ms: number };
export type StepKind = MacroStep["kind"];

export type Action =
  | { kind: "launch"; target: string; args: string[]; cwd?: string | null }
  | { kind: "keys"; combo: string[] }
  | { kind: "media"; key: MediaKey }
  | { kind: "micMute"; mode: MicMode }
  | { kind: "volume"; level: number }
  | { kind: "audioOutput"; devices: AudioDevice[] }
  | { kind: "folder"; pages: Page[] }
  | { kind: "openPage"; pageId: string }
  | { kind: "text"; text: string }
  | { kind: "system"; command: SystemCommand }
  | { kind: "macro"; steps: MacroStep[] };

export type ActionKind = Action["kind"];

/** Every sensor an indicator may show. Mirrors `src-tauri/src/sensors/catalog.rs` (a Rust test
 * checks both lists are identical); the catalogue command adds unit, range and availability. */
export type SensorId =
  | "gpu.temp"
  | "gpu.load"
  | "gpu.clock"
  | "gpu.memclock"
  | "gpu.power"
  | "gpu.fan"
  | "gpu.fanrpm"
  | "gpu.vram"
  | "gpu.limits"
  | "gpu.name"
  | "gpu.hot"
  | "gpu.memtemp"
  | "cpu.temp"
  | "cpu.load"
  | "cpu.clock"
  | "cpu.power"
  | "cpu.cores"
  | "cpu.cores.temp"
  | "cpu.cores.clock"
  | "cpu.name"
  | "cpu.pkg"
  | "cpu.ccdp"
  | "ram"
  | "fps"
  | "fps.app"
  | "fps.avg"
  | "fps.low"
  | "fps.low01"
  | "fps.ft"
  | "sys.dr"
  | "sys.dw"
  | "sys.free"
  | "sys.disks"
  | "sys.nd"
  | "sys.nu"
  | "sys.up"
  | "sys.clock";

export type SensorKind = "num" | "multi" | "flags" | "text";
export type SensorGroup = "gpu" | "cpu" | "memory" | "fps" | "system";

/** One entry of the sensor catalogue. */
export interface SensorInfo {
  id: SensorId;
  group: SensorGroup;
  kind: SensorKind;
  unit: string;
  min: number;
  max: number;
  decimals: number;
  /** `false` for sensors announced but not delivered yet (grey them out). */
  available: boolean;
}

export type IndicatorStyle =
  "needle" | "ring" | "leds" | "number" | "text" | "bar" | "graph" | "cores" | "limits";
export type Orientation = "horizontal" | "vertical";
export type LoadMode = "bar" | "arc" | "mini";

/** A read-only sensor display. It has no action: pressing it does nothing. */
export interface Indicator {
  id: string;
  style: IndicatorStyle;
  x: number;
  y: number;
  w: number;
  h: number;
  sensor: SensorId;
  label: string;
  unit: string;
  min: number;
  max: number;
  warnFrom?: number | null;
  redFrom?: number | null;
  color?: string | null;
  orientation?: Orientation | null;
  load?: { mode: LoadMode; sensor: SensorId } | null;
  secondary?: SensorId | null;
  subtitle?: SensorId | null;
}

export interface Button {
  id: string;
  label: string;
  icon?: string | null;
  /** Id of a picture stored on the PC (64 hex characters), drawn instead of the icon. */
  image?: string | null;
  color?: string | null;
  action?: Action | null;
  /** The panel asks for a second tap before sending the press. */
  confirm?: boolean;
  /** Grid cell and size; all four or none (then the button sits in the next cell by index). */
  x?: number | null;
  y?: number | null;
  w?: number | null;
  h?: number | null;
}

/** When the panel shows a page by itself; absent when the page has no rule. */
export interface AutoShow {
  /** Executable file names such as `obs64.exe`. */
  programs?: string[];
  /** Any program taken for a game. */
  games?: boolean;
}

export interface Page {
  autoShow?: AutoShow | null;
  id: string;
  name: string;
  columns: number;
  rows: number;
  buttons: Button[];
  indicators: Indicator[];
}

export interface SensorsConfig {
  lhmEnabled: boolean;
  lhmPort: number;
  afterburnerEnabled: boolean;
}

export interface Config {
  port: number;
  lanEnabled: boolean;
  lanPort: number;
  discovery: boolean;
  /** Look for a newer SideDeck at startup and once a day. */
  checkUpdates: boolean;
  adbAutoReverse: boolean;
  adbAutoOpen: boolean;
  theme: Theme;
  animation: Animation;
  /** Let the panel change page with the program in front (needs page rules). */
  autoPages: boolean;
  /** Fixed brightness of the device in percent; absent means its own. */
  panelBrightness?: number | null;
  sensors: SensorsConfig;
  pages: Page[];
  schemaVersion: number;
}

/** The listener a device connects through: the cable or the network. */
export type Transport = "usb" | "wifi";

export interface DeviceInfo {
  id: string;
  name: string;
  createdAt: number;
  lastSeen: number;
  /** Of its latest connection; null until it has connected. */
  lastTransport: Transport | null;
  /** Null while it is not connected. "resting" is the screen-off wait for the PC unlock. */
  connection: { activity: "connected" | "resting"; transport: Transport } | null;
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

/** Renames a paired device on the PC. */
export function renameDevice(id: string, name: string): Promise<void> {
  return invoke("rename_device", { id, name });
}

/** Revokes a paired device; resolves to whether it existed. */
export function revokeDevice(id: string): Promise<boolean> {
  return invoke<boolean>("revoke_device", { id });
}

/** The output devices connected to the PC now. */
export function listAudioOutputs(): Promise<AudioDevice[]> {
  return invoke<AudioDevice[]>("list_audio_outputs");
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

/** Runs `handler` when the window is about to close: it waits for [`closeEditor`], a few seconds
 * at most. Returns the unsubscribe function. */
export function onEditorClosing(handler: () => void): Promise<() => void> {
  return listen("editor-closing", handler);
}

/** Closes the window, once nothing is left to save. */
export function closeEditor(): Promise<void> {
  return invoke("close_editor");
}

/** Executable names of the programs that have a window open on the PC. */
export function listPrograms(): Promise<string[]> {
  return invoke<string[]>("list_programs");
}

/** The sensors an indicator may use, with unit, range and availability. */
export function sensorCatalog(): Promise<SensorInfo[]> {
  return invoke<SensorInfo[]>("sensor_catalog");
}

/** A fresh default "Sensors" page. Nothing is saved: put it in the draft and save as usual. */
export function resetDefaultPage(): Promise<Page> {
  return invoke<Page>("reset_default_page");
}
