import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...args: unknown[]) => invoke(...args) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

import {
  getAutostart,
  getConfig,
  keyNames,
  listDevices,
  pickPath,
  renameDevice,
  revokeDevice,
  saveConfig,
  setAutostart,
  resetDefaultPage,
  sensorCatalog,
  setLan,
  takePairingRequest,
  validateKeys,
  type Config,
} from "./config";

const config: Config = {
  port: 47130,
  lanEnabled: false,
  lanPort: 47132,
  discovery: true,
  checkUpdates: true,
  adbAutoReverse: true,
  adbAutoOpen: false,
  theme: "dark",
  animation: "continuous",
  autoPages: true,
  sensors: { lhmEnabled: true, lhmPort: 8085, afterburnerEnabled: true },
  pages: [],
  schemaVersion: 1,
};

describe("config api", () => {
  beforeEach(() => invoke.mockReset());

  it("calls the typed commands with the expected arguments", async () => {
    invoke.mockResolvedValue(null);
    await getConfig();
    expect(invoke).toHaveBeenLastCalledWith("get_config");
    await saveConfig(config);
    expect(invoke).toHaveBeenLastCalledWith("save_config", { config });
    await listDevices();
    expect(invoke).toHaveBeenLastCalledWith("list_devices");
    await renameDevice("abc", "Sofa");
    expect(invoke).toHaveBeenLastCalledWith("rename_device", { id: "abc", name: "Sofa" });
    await revokeDevice("abc");
    expect(invoke).toHaveBeenLastCalledWith("revoke_device", { id: "abc" });
    await keyNames();
    expect(invoke).toHaveBeenLastCalledWith("key_names");
    await validateKeys(["ctrl", "c"]);
    expect(invoke).toHaveBeenLastCalledWith("validate_keys", { combo: ["ctrl", "c"] });
    await getAutostart();
    expect(invoke).toHaveBeenLastCalledWith("get_autostart");
    await setAutostart(true);
    expect(invoke).toHaveBeenLastCalledWith("set_autostart", { enabled: true });
    await setLan(true, false);
    expect(invoke).toHaveBeenLastCalledWith("set_lan", { enabled: true, discovery: false });
    await takePairingRequest();
    expect(invoke).toHaveBeenLastCalledWith("take_pairing_request");
    await pickPath(true);
    expect(invoke).toHaveBeenLastCalledWith("pick_path", { folder: true });
    await sensorCatalog();
    expect(invoke).toHaveBeenLastCalledWith("sensor_catalog");
    await resetDefaultPage();
    expect(invoke).toHaveBeenLastCalledWith("reset_default_page");
  });

  it("returns what the backend answers", async () => {
    invoke.mockResolvedValueOnce({ valid: false, invalid: ["x"] });
    expect(await validateKeys(["x"])).toEqual({ valid: false, invalid: ["x"] });
  });

  it("propagates backend errors", async () => {
    invoke.mockRejectedValueOnce({ kind: "config", message: "invalid" });
    await expect(saveConfig(config)).rejects.toMatchObject({ message: "invalid" });
  });
});
