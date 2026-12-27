import { beforeEach, describe, expect, it, vi } from "vitest";

const { invoke, Channel } = vi.hoisted(() => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: (message: unknown) => void = () => {};
  },
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invoke(...args),
  Channel,
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

import {
  checkNow,
  downloadPercent,
  installNow,
  setBeforeInstall,
  later,
  update,
  updateNotice,
} from "./update.svelte";

const found = {
  supported: true,
  currentVersion: "0.1.0",
  version: "0.2.0",
  dismissed: false,
  installing: false,
};

/** Answers every command; `install` gets the progress channel. */
function answer(install: (channel: InstanceType<typeof Channel>) => unknown, check = "available") {
  invoke.mockImplementation(
    async (command: string, args?: { onProgress: InstanceType<typeof Channel> }) => {
      if (command === "install_update") return install(args!.onProgress);
      if (command === "check_for_update") return check;
      if (command === "update_status") return found;
      return undefined;
    },
  );
}

describe("updates", () => {
  beforeEach(() => {
    invoke.mockReset();
    update.status = null;
    update.phase = "idle";
    update.checked = null;
    update.declined = false;
    update.installError = "";
    update.checkError = "";
  });

  it("does not install while something would be lost", async () => {
    answer(() => "restarting");
    setBeforeInstall(async () => false);
    await installNow();
    expect(invoke.mock.calls.map(([command]) => command)).not.toContain("install_update");
    expect(update.phase).toBe("idle");
    expect(update.installError).toBeTruthy();
    setBeforeInstall(async () => true);
  });

  it("computes the download percentage", () => {
    expect(downloadPercent(50, 200)).toBe(25);
    expect(downloadPercent(300, 200)).toBe(100);
    expect(downloadPercent(10, null)).toBeNull();
    expect(downloadPercent(10, 0)).toBeNull();
  });

  it("sends nothing but the progress channel to the commands", async () => {
    answer(() => "declined");
    await checkNow();
    expect(invoke).toHaveBeenCalledWith("check_for_update");
    await installNow();
    const install = invoke.mock.calls.find(([command]) => command === "install_update")!;
    expect(Object.keys(install[1] as object)).toEqual(["onProgress"]);
    await later();
    expect(invoke).toHaveBeenCalledWith("dismiss_update");
  });

  it("shows the progress and stays busy while the app restarts", async () => {
    const seen: unknown[] = [];
    answer((channel) => {
      channel.onmessage({ downloaded: 1, total: 4 });
      seen.push([update.phase, update.percent]);
      channel.onmessage({ downloaded: 4, total: 4 });
      seen.push([update.phase, update.percent]);
      return "restarting";
    });
    await installNow();
    expect(seen).toEqual([
      ["downloading", 25],
      ["installing", 100],
    ]);
    expect(update.phase).toBe("installing");
  });

  it("lets a declined prompt be retried", async () => {
    answer(() => "declined");
    await installNow();
    expect(update.declined).toBe(true);
    expect(update.phase).toBe("idle");
    answer(() => "restarting");
    await installNow();
    expect(update.declined).toBe(false);
  });

  it("keeps the failure of an install", async () => {
    answer(() => Promise.reject({ kind: "update", message: "bad signature" }));
    await installNow();
    expect(update.installError).toBe("bad signature");
    expect(update.phase).toBe("idle");
  });

  it("offers a found version next to the check, even after Later", async () => {
    answer(() => "declined");
    await checkNow();
    expect(updateNotice()).toBe("available");
    update.status = { ...found, dismissed: true };
    update.checked = null;
    expect(updateNotice()).toBe("available");
  });

  it("says so when there is nothing newer", async () => {
    invoke.mockImplementation(async (command: string) =>
      command === "check_for_update" ? "upToDate" : { ...found, version: null },
    );
    await checkNow();
    expect(updateNotice()).toBe("upToDate");
    // A later automatic check wins over the old answer.
    update.status = found;
    expect(updateNotice()).toBe("available");
  });

  it("keeps the failure of a check", async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === "check_for_update") throw { kind: "update", message: "offline" };
      return { ...found, version: null };
    });
    await checkNow();
    expect(update.checkError).toBe("offline");
    expect(update.phase).toBe("idle");
    expect(updateNotice()).toBe("none");
  });

  it("starts an install only once", async () => {
    let finish: (outcome: string) => void = () => {};
    answer(() => new Promise((resolve) => (finish = resolve)));
    const first = installNow();
    await installNow();
    await checkNow();
    expect(updateNotice()).toBe("installing");
    finish("declined");
    await first;
    expect(invoke.mock.calls.filter(([command]) => command === "install_update")).toHaveLength(1);
    expect(invoke).not.toHaveBeenCalledWith("check_for_update");
  });

  it("does not start over an install the PC is already running", async () => {
    update.status = { ...found, installing: true };
    await installNow();
    await checkNow();
    expect(invoke).not.toHaveBeenCalled();
    expect(updateNotice()).toBe("installing");
  });

  it("reports a build without updates", async () => {
    answer(() => "unavailable", "unavailable");
    await checkNow();
    expect(update.checked).toBe("unavailable");
  });
});
