import { invoke } from "@tauri-apps/api/core";

export interface AdbDevice {
  serial: string;
  state: string;
  reversed: boolean;
}

export type CpuServiceState =
  | "notInstalled"
  | "stopped"
  | "waiting"
  | "untrusted"
  | "pawnIoMissing"
  | "unsupportedCpu"
  | "driverError"
  | "appOutdated"
  | "ok";

export type FpsServiceState =
  | "notInstalled"
  | "stopped"
  | "waiting"
  | "untrusted"
  | "serviceOutdated"
  | "appOutdated"
  | "accessDenied"
  | "sessionLimit"
  | "error"
  | "ok";

export interface Sources {
  native: boolean;
  lhm: boolean;
  afterburner: boolean;
  rtss: boolean;
  cpuService: CpuServiceState;
  fpsService: FpsServiceState;
}

/** Wi-Fi mode as the PC reports it. */
export interface LanStatus {
  enabled: boolean;
  /** Addresses serving right now, as `ip:port`. */
  listening: string[];
  /** Enabled, but no Windows network is classified Private, so nothing is served. */
  noPrivateNetwork: boolean;
  /** Certificate fingerprint in groups of four hex digits; empty until it exists. */
  fingerprint: string;
  error: string | null;
}

export interface Status {
  port: number;
  serverRunning: boolean;
  serverError: string | null;
  adbAvailable: boolean;
  adbDevices: AdbDevice[];
  pairedDevices: number;
  pairingCodeActive: boolean;
  sources: Sources;
  lan: LanStatus;
  lanPort: number;
  discovery: boolean;
}

export interface PairingCode {
  code: string;
  /** Four Crockford base32 characters typed with the code so the device can authenticate this PC. */
  tag: string;
  expiresInSecs: number;
  /** The pairing QR (rows of `0`/`1` modules); null while Wi-Fi mode is not serving. */
  qr: { rows: string[] } | null;
}

/** Error shape serialized by the Rust `AppError`. */
export interface AppError {
  kind: string;
  message: string;
}

/** Server, adb, pairing and sensor-source overview. */
export function getStatus(): Promise<Status> {
  return invoke<Status>("get_status");
}

/** Issues a new six-digit pairing code (valid for two minutes). */
export function newPairingCode(): Promise<PairingCode> {
  return invoke<PairingCode>("new_pairing_code");
}

/** Best-effort text of whatever `invoke` rejected with. */
export function errorMessage(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    return String((error as AppError).message);
  }
  return String(error);
}
