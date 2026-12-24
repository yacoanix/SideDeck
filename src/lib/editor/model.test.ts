import { describe, expect, it } from "vitest";
import type { Button, Config, Page } from "../api/config";
import {
  buttonIssues,
  collectPages,
  danglingLinks,
  defaultAction,
  joinArgs,
  launchIssues,
  moveItem,
  newButton,
  newId,
  newPage,
  parseArgs,
  tidyButton,
  validColor,
  validPort,
  liveFolderPages,
  autoShowRule,
  LIMITS,
  notChosen,
  programIssue,
} from "./model";
import { replaceButton } from "./layout";
import { formatTimestamp } from "./format";

const check = (button: Button, pageIds: string[] = []) =>
  buttonIssues({ button, pageIds: new Set(pageIds) }).map((i) => i.message);

describe("editor model", () => {
  it("keeps the placement of a button when tidying it (regression)", () => {
    const placed = { ...newButton(), label: " a ", x: 0, y: 2, w: 3, h: 1 };
    expect(tidyButton(placed)).toEqual({ id: placed.id, label: "a", x: 0, y: 2, w: 3, h: 1 });
    expect(tidyButton({ ...newButton(), x: 1 })).not.toHaveProperty("x");
  });

  it("creates unique ids and blank defaults", () => {
    expect(newId("b")).toMatch(/^b-[0-9a-f]{8}$/);
    expect(newId("b")).not.toBe(newId("b"));
    expect(newPage("x")).toMatchObject({
      name: "x",
      columns: 4,
      rows: 3,
      buttons: [],
      indicators: [],
    });
    expect(newButton().action).toBeNull();
  });

  it("reorders without mutating", () => {
    const list = [1, 2, 3];
    expect(moveItem(list, 0, 2)).toEqual([2, 3, 1]);
    expect(moveItem(list, 2, 1)).toEqual([1, 3, 2]);
    expect(moveItem(list, 0, 5)).toEqual([1, 2, 3]);
    expect(moveItem(list, 1, 1)).toEqual([1, 2, 3]);
    expect(list).toEqual([1, 2, 3]);
  });

  it("validates colors like the PC", () => {
    for (const ok of ["#abc", "#A1B2C3"]) expect(validColor(ok)).toBe(true);
    for (const bad of ["red", "#abcd", "abc", "#ggg", ""]) expect(validColor(bad)).toBe(false);
  });

  it("splits arguments one per line", () => {
    expect(parseArgs("a b\r\n\n  --x  \n")).toEqual(["a b", "--x"]);
    expect(joinArgs(["a", "b"])).toBe("a\nb");
  });

  it("validates launch targets", () => {
    expect(launchIssues("notepad.exe", ["a"], "")).toEqual([]);
    expect(launchIssues("C:\\Tools\\x.exe", [], "C:\\")).toEqual([]);
    expect(launchIssues("https://example.com", [], "")).toEqual([]);
    const msgs = (t: string, a: string[] = [], c = "") =>
      launchIssues(t, a, c).map((i) => i.message);
    expect(msgs("")).toEqual(["error.target.empty"]);
    expect(msgs("javascript:alert(1)")).toEqual(["error.target.scheme"]);
    expect(msgs("file:///C:/x.exe")).toEqual(["error.target.scheme"]);
    expect(msgs("https://")).toEqual(["error.target.url"]);
    expect(msgs("https:///x")).toEqual(["error.target.url"]);
    expect(msgs("https://a.org/", ["x"])).toEqual(["error.target.urlArgs"]);
    expect(msgs("a\nb")).toEqual(["error.target.invalid"]);
    expect(msgs("x.exe", ["a\nb"])).toEqual(["error.args.invalid"]);
    expect(msgs("x.exe", [], "a\nb")).toEqual(["error.cwd.invalid"]);
  });

  it("validates a button form", () => {
    const base: Button = { id: "b", label: "ok" };
    expect(check(base)).toEqual([]);
    expect(check({ ...base, color: "red" })).toEqual(["error.color.invalid"]);
    expect(check({ ...base, label: "x".repeat(65) })).toEqual(["error.label.long"]);
    expect(check({ ...base, icon: "x".repeat(17) })).toEqual(["error.icon.long"]);
    // Emoji count as one character, like Rust's chars().
    expect(check({ ...base, icon: "\u{1F3AE}".repeat(16) })).toEqual([]);
    expect(check({ ...base, action: { kind: "keys", combo: [] } })).toEqual(["error.combo.size"]);
    expect(check({ ...base, action: { kind: "keys", combo: ["ctrl", "c"] } })).toEqual([]);
    expect(check({ ...base, action: { kind: "openPage", pageId: "x" } }, ["p"])).toEqual([
      "error.page.missing",
    ]);
    expect(check({ ...base, action: { kind: "openPage", pageId: "p" } }, ["p"])).toEqual([]);
    expect(check({ ...base, action: { kind: "folder", pages: [] } })).toEqual([
      "error.folder.empty",
    ]);
    expect(check({ ...base, action: { kind: "media", key: "next" } })).toEqual([]);
  });

  it("lists pages with their folder path and finds dangling links", () => {
    const inner: Page = {
      id: "in",
      name: "Inner",
      columns: 1,
      rows: 1,
      buttons: [],
      indicators: [],
    };
    const top: Page = {
      id: "top",
      name: "Top",
      columns: 2,
      rows: 2,
      indicators: [],
      buttons: [
        { id: "f", label: "Tools", action: { kind: "folder", pages: [inner] } },
        { id: "l", label: "l", action: { kind: "openPage", pageId: "ghost" } },
      ],
    };
    expect(collectPages([top])).toEqual([
      { id: "top", label: "Top" },
      { id: "in", label: "Top / Tools / Inner" },
    ]);
    const config: Config = {
      port: 1,
      lanEnabled: false,
      lanPort: 47132,
      discovery: true,
      checkUpdates: true,
      adbAutoReverse: true,
      adbAutoOpen: false,
      theme: "dark",
      animation: "continuous",
      sensors: { lhmEnabled: true, lhmPort: 8085, afterburnerEnabled: true },
      pages: [top],
      autoPages: true,
      schemaVersion: 1,
    };
    expect(danglingLinks(config)).toEqual(["l"]);
  });

  it("builds default actions per kind and tidies optional fields", () => {
    expect(defaultAction("media", [])).toEqual({ kind: "media", key: "playPause" });
    expect(defaultAction("openPage", ["p1"])).toEqual({ kind: "openPage", pageId: "p1" });
    const folder = defaultAction("folder", []);
    expect(folder.kind === "folder" && folder.pages).toHaveLength(1);
    expect(tidyButton({ id: "a", label: " hi ", icon: " ", color: "", action: null })).toEqual({
      id: "a",
      label: "hi",
    });
    expect(tidyButton({ id: "a", label: "x", icon: "E", color: "#fff" })).toEqual({
      id: "a",
      label: "x",
      icon: "E",
      color: "#fff",
    });
    const image = "a".repeat(64);
    expect(tidyButton({ id: "a", label: "x", image }).image).toBe(image);
    expect(tidyButton({ id: "a", label: "x", image: "" })).not.toHaveProperty("image");
  });

  it("validates ports", () => {
    for (const ok of [1, 8085, 65535]) expect(validPort(ok)).toBe(true);
    for (const bad of [0, -1, 65536, 1.5, Number.NaN]) expect(validPort(bad)).toBe(false);
  });

  it("formats timestamps defensively", () => {
    expect(formatTimestamp(0)).toBe("-");
    expect(formatTimestamp(Number.NaN)).toBe("-");
    expect(formatTimestamp(1_700_000_000, "en-US")).toContain("2023");
  });
});

describe("automatic page rules", () => {
  it("accept bare executable names only, once each and up to the limit", () => {
    expect(programIssue("obs64.exe", [])).toBeNull();
    expect(programIssue("My Game.EXE", ["obs64.exe"])).toBeNull();
    for (const name of [
      "",
      ".exe",
      "obs64",
      " a.exe",
      "C:\\a.exe",
      "bin/a.exe",
      "*.exe",
      "a\n.exe",
      `${"a".repeat(LIMITS.programName)}.exe`,
    ]) {
      expect(programIssue(name, []), name).toBe("error.program.invalid");
    }
    expect(programIssue("OBS64.exe", ["obs64.exe"])).toBe("error.program.duplicate");
    const full = Array.from({ length: LIMITS.programs }, (_, i) => `p${i}.exe`);
    expect(programIssue("more.exe", full)).toBe("error.program.full");
  });

  it("leave no empty rule behind", () => {
    expect(autoShowRule([], false)).toBeNull();
    expect(autoShowRule([], true)).toEqual({ games: true });
    expect(autoShowRule(["a.exe"], false)).toEqual({ programs: ["a.exe"] });
  });

  it("offer the open programs that are not chosen yet", () => {
    expect(notChosen(["Code.exe", "obs64.exe"], ["OBS64.EXE"])).toEqual(["Code.exe"]);
  });
});

describe("folder pages", () => {
  const inside = newPage("in");
  const folder: Button = { id: "f", label: "F", action: { kind: "folder", pages: [inside] } };

  it("are edited in place only for a folder that is already in the config", () => {
    expect(liveFolderPages(folder, false)?.[0]).toBe(inside);
    expect(liveFolderPages(folder, true)).toBeNull();
    expect(liveFolderPages(newButton(), false)).toBeNull();
  });

  it("survive applying the rest of the folder button", () => {
    const page = { ...newPage("t"), buttons: [folder] };
    const pages = liveFolderPages(folder, false) ?? [];
    pages[0] = { ...inside, buttons: [{ ...newButton(), id: "x", x: 2, y: 1, w: 1, h: 1 }] };
    const edited = tidyButton({ ...folder, label: "Renamed", action: { kind: "folder", pages } });
    const next = replaceButton(page, 0, edited).buttons[0];
    expect(next.label).toBe("Renamed");
    expect(liveFolderPages(next, false)?.[0].buttons[0]).toMatchObject({ id: "x", x: 2 });
  });
});
