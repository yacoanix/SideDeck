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
  cpuService: CpuServiceState;
  fpsService: FpsServiceState;
  /** Some GPU value comes from Windows' own reading of an AMD or Intel GPU: experimental. */
  gpuExperimental: boolean;
}

export type PawnIoState = "missing" | "outdated" | "current";

export type PawnIoOutcome =
  "installed" | "rebootRequired" | "failed" | "cancelled" | "openedWebsite";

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
  /** CPU temperature and power are experimental on Intel. */
  intelCpu: boolean;
  pawnIo: PawnIoState;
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

/** Runs the bundled PawnIO setup (Windows asks for permission) or opens its website. */
export function installPawnIo(): Promise<PawnIoOutcome> {
  return invoke<PawnIoOutcome>("install_pawnio");
}

/** Opens the page with the latest installer in the browser. */
export function openReleasesPage(): Promise<void> {
  return invoke("open_releases_page");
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
