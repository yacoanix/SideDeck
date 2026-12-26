import { render } from "svelte/server";
import { describe, expect, it } from "vitest";
import type { ImportEntry } from "../api/backup";
import { t } from "../i18n";
import ImportActions from "./ImportActions.svelte";

const html = (actions: ImportEntry[]) => render(ImportActions, { props: { actions } }).body;

const nothing = t("backup.preview.noActions");
const typing = t("backup.preview.typing");

describe("the list of actions of a backup", () => {
  it("shows every step of a macro, in order, and warns about typing", () => {
    const body = html([
      {
        label: "Volume",
        action: {
          kind: "macro",
          steps: [
            { kind: "keys", combo: ["win", "r"] },
            { kind: "delay", ms: 500 },
            { kind: "text", text: "calc.exe" },
            { kind: "keys", combo: ["enter"] },
          ],
        },
      },
    ]);
    const at = ["Volume", "win + r", "500 ms", "calc.exe", "enter"].map((s) => body.indexOf(s));
    expect(at).not.toContain(-1);
    expect(at).toEqual([...at].sort((a, b) => a - b));
    expect(body).toContain(typing);
    expect(body).not.toContain(nothing);
  });

  it("shows what a launch and a system command do, without the typing warning", () => {
    const body = html([
      { label: "", action: { kind: "launch", target: "a.exe", args: ["--b"], cwd: "C:\\c" } },
      { label: "Off", action: { kind: "system", command: "shutdown" } },
    ]);
    for (const text of ["a.exe", "--b", "C:\\c", t("action.system.shutdown")]) {
      expect(body).toContain(text);
    }
    expect(body).toContain(t("backup.preview.noLabel"));
    expect(body).not.toContain(typing);
  });

  it("shows the level and the device names of sound buttons", () => {
    const body = html([
      { label: "Low", action: { kind: "volume", level: 15 } },
      {
        label: "Swap",
        action: {
          kind: "audioOutput",
          devices: [
            { id: "id-1", name: "Speakers" },
            { id: "id-2", name: "Headphones" },
          ],
        },
      },
    ]);
    for (const text of ["15 %", "Speakers", "Headphones", t("action.kind.audioOutput")]) {
      expect(body).toContain(text);
    }
    expect(body).not.toContain("id-1");
    expect(body).not.toContain(typing);
  });

  it("says nothing runs only when there is nothing to list", () => {
    expect(html([])).toContain(nothing);
  });
});
