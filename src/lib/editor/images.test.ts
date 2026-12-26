import { describe, expect, it } from "vitest";
import { isProgramPath, previewUri, searchIcons } from "./images";

const icons = [
  { name: "volume-off", tags: ["sound", "mute"], svg: '<svg stroke="currentColor"/>' },
  { name: "camera", tags: ["photo"], svg: "<svg/>" },
];

describe("button images", () => {
  it("offers the program icon only for full local .exe paths", () => {
    expect(isProgramPath("C:\\Windows\\notepad.EXE")).toBe(true);
    for (const bad of [
      "notepad.exe",
      "\\\\host\\share\\a.exe",
      "https://x/a.exe",
      "C:\\a.lnk",
      "",
    ]) {
      expect(isProgramPath(bad), bad).toBe(false);
    }
  });

  it("searches names and tags", () => {
    const names = (q: string) => searchIcons(icons, q).map((i) => i.name);
    expect(names("")).toEqual(["volume-off", "camera"]);
    expect(names("MUTE vol")).toEqual(["volume-off"]);
    expect(names("zzz")).toEqual([]);
  });

  it("previews an icon in the chosen color", () => {
    expect(decodeURIComponent(previewUri(icons[0].svg, "#ff0000"))).toContain('stroke="#ff0000"');
  });
});
