import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...args: unknown[]) => invoke(...args) }));

import { errorMessage, getStatus, newPairingCode } from "./status";

describe("status api", () => {
  beforeEach(() => invoke.mockReset());

  it("calls the typed commands", async () => {
    invoke.mockResolvedValueOnce({ port: 47130 });
    expect((await getStatus()).port).toBe(47130);
    expect(invoke).toHaveBeenLastCalledWith("get_status");

    invoke.mockResolvedValueOnce({ code: "123456", tag: "PWN5", expiresInSecs: 120, qr: null });
    const issued = await newPairingCode();
    expect(issued.code).toBe("123456");
    expect(issued.tag).toBe("PWN5");
    expect(invoke).toHaveBeenLastCalledWith("new_pairing_code");
  });

  it("extracts the message of a serialized AppError", () => {
    expect(errorMessage({ kind: "io", message: "boom" })).toBe("boom");
    expect(errorMessage("plain")).toBe("plain");
  });
});
