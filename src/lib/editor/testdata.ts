/** A slice of the sensor catalogue (`sensors/catalog.rs`) for the editor tests. */

import type { SensorGroup, SensorId, SensorInfo, SensorKind } from "../api/config";

const row = (
  id: SensorId,
  group: SensorGroup,
  kind: SensorKind,
  unit: string,
  max: number,
): SensorInfo => ({ id, group, kind, unit, min: 0, max, decimals: 0, available: true });

export const CATALOG: SensorInfo[] = [
  row("gpu.temp", "gpu", "num", "°C", 100),
  row("gpu.load", "gpu", "num", "%", 100),
  row("gpu.clock", "gpu", "num", "MHz", 3000),
  row("gpu.limits", "gpu", "flags", "", 1),
  row("gpu.name", "gpu", "text", "", 1),
  row("cpu.temp", "cpu", "num", "°C", 100),
  row("cpu.load", "cpu", "num", "%", 100),
  row("cpu.cores", "cpu", "multi", "%", 100),
  row("ram", "memory", "num", "GB", 32),
  row("fps", "fps", "num", "FPS", 240),
];
