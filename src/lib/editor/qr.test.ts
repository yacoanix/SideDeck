import { describe, expect, it } from "vitest";
import { qrShape } from "./qr";

describe("qrShape", () => {
  it("draws one rectangle per run of dark modules inside the quiet zone", () => {
    const { size, path } = qrShape(["110", "001", "101"]);
    expect(size).toBe(11);
    expect(path).toBe("M4 4h2v1h-2zM6 5h1v1h-1zM4 6h1v1h-1zM6 6h1v1h-1z");
  });

  it("has no modules for an empty matrix", () => {
    expect(qrShape([])).toEqual({ size: 8, path: "" });
  });
});
