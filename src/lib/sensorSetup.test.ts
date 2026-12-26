import { describe, expect, it } from "vitest";

import type { Sources } from "./api/status";
import { experimentalCpu, sensorProblems } from "./sensorSetup";

const sources = (changes: Partial<Sources> = {}): Sources => ({
  native: true,
  lhm: false,
  afterburner: false,
  gpuExperimental: false,
  cpuService: "ok",
  fpsService: "ok",
  ...changes,
});

describe("sensorProblems", () => {
  it("says nothing when everything is in place", () => {
    expect(sensorProblems(sources(), "current")).toEqual([]);
  });

  it("offers only the installer while the service is missing", () => {
    const missing = sources({ cpuService: "notInstalled", fpsService: "notInstalled" });
    expect(sensorProblems(missing, "missing")).toEqual(["serviceMissing"]);
  });

  it("reports an old service and a missing or old PawnIO", () => {
    const old = sources({ fpsService: "serviceOutdated" });
    expect(sensorProblems(old, "outdated")).toEqual(["serviceOutdated", "pawnIoOutdated"]);
    expect(sensorProblems(sources({ cpuService: "pawnIoMissing" }), "missing")).toEqual([
      "pawnIoMissing",
    ]);
  });

  it("does not offer PawnIO for an unsupported CPU", () => {
    expect(sensorProblems(sources({ cpuService: "unsupportedCpu" }), "missing")).toEqual([]);
  });
});

describe("experimentalCpu", () => {
  it("is said only on Intel with a service that reads the CPU", () => {
    expect(experimentalCpu(sources(), true)).toBe(true);
    expect(experimentalCpu(sources({ cpuService: "driverError" }), true)).toBe(true);
    expect(experimentalCpu(sources(), false)).toBe(false);
    // An older service does not read Intel.
    expect(experimentalCpu(sources({ cpuService: "unsupportedCpu" }), true)).toBe(false);
    expect(experimentalCpu(sources({ cpuService: "notInstalled" }), true)).toBe(false);
  });
});
