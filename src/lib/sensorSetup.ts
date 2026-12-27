import type { PawnIoState, Sources } from "#lib/api/status.ts";

export type SensorProblem =
  "serviceMissing" | "serviceOutdated" | "pawnIoMissing" | "pawnIoOutdated";

/**
 * Whether to say that the CPU readings are experimental. Only with a service that reads this CPU:
 * an older one reports Intel as unsupported.
 */
export function experimentalCpu(sources: Sources, intelCpu: boolean): boolean {
  return intelCpu && ["ok", "pawnIoMissing", "driverError"].includes(sources.cpuService);
}

/** What the status panel offers to fix. */
export function sensorProblems(sources: Sources, pawnIo: PawnIoState): SensorProblem[] {
  // The installer brings the service and PawnIO, so there is nothing else to offer.
  if (sources.cpuService === "notInstalled") return ["serviceMissing"];
  const problems: SensorProblem[] = [];
  if (sources.fpsService === "serviceOutdated") problems.push("serviceOutdated");
  // Without a supported CPU the driver is never opened.
  if (sources.cpuService !== "unsupportedCpu") {
    if (pawnIo === "missing") problems.push("pawnIoMissing");
    if (pawnIo === "outdated") problems.push("pawnIoOutdated");
  }
  return problems;
}
