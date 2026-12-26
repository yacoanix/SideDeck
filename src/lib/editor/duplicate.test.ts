import { describe, expect, it } from "vitest";
import type { Button, Page } from "../api/config";
import { translate } from "../i18n";
import { copyButton, copyPage } from "./duplicate";
import { MAX_ELEMENTS, duplicateButton } from "./layout";
import { LIMITS, charCount } from "./model";

const counter = () => {
  let n = 0;
  return (prefix: string) => `${prefix}-new${++n}`;
};

const page = (id: string, buttons: Button[], extra: Partial<Page> = {}): Page => ({
  id,
  name: "Page",
  columns: 4,
  rows: 3,
  buttons,
  indicators: [],
  ...extra,
});

const button = (id: string, extra: Partial<Button> = {}): Button => ({
  id,
  label: id,
  ...extra,
});

const link = (id: string, pageId: string) => button(id, { action: { kind: "openPage", pageId } });

const tree = () =>
  page(
    "top",
    [
      button("folder", {
        action: {
          kind: "folder",
          pages: [
            page("in1", [link("toTop", "top"), link("toSibling", "in2"), link("out", "other")]),
            page("in2", [
              button("deep", {
                action: { kind: "folder", pages: [page("in3", [link("toIn1", "in1")])] },
              }),
            ]),
          ],
        },
      }),
      link("self", "top"),
      link("away", "other"),
    ],
    { autoShow: { games: true } },
  );

const allIds = (p: Page): string[] => [
  p.id,
  ...p.indicators.map((i) => i.id),
  ...p.buttons.flatMap((b) => [
    b.id,
    ...(b.action?.kind === "folder" ? b.action.pages.flatMap(allIds) : []),
  ]),
];

const folderPages = (b: Button): Page[] => {
  if (b.action?.kind !== "folder") throw new Error("not a folder");
  return b.action.pages;
};

const target = (b: Button) => (b.action?.kind === "openPage" ? b.action.pageId : null);

describe("duplicating a page", () => {
  it("renews every id and points links inside the copy to the copies", () => {
    const original = tree();
    const before = structuredClone(original);
    const copy = copyPage(original, (name) => `${name} (copy)`, counter());

    expect(original).toEqual(before);
    const ids = allIds(copy);
    expect(new Set(ids).size).toBe(ids.length);
    expect(ids.filter((id) => allIds(original).includes(id))).toEqual([]);

    const [in1, in2] = folderPages(copy.buttons[0]);
    expect(target(in1.buttons[0])).toBe(copy.id);
    expect(target(in1.buttons[1])).toBe(in2.id);
    expect(target(in1.buttons[2])).toBe("other");
    expect(target(folderPages(in2.buttons[0])[0].buttons[0])).toBe(in1.id);
    expect(target(copy.buttons[1])).toBe(copy.id);
    expect(target(copy.buttons[2])).toBe("other");
  });

  it("drops the page rule and keeps fields it does not know", () => {
    const original = tree();
    Object.assign(original.buttons[1], { later: 1 });
    const copy = copyPage(original, (name) => name, counter());
    expect("autoShow" in copy).toBe(false);
    expect(copy.buttons[1]).toMatchObject({ later: 1, label: "self" });
  });

  it("names the copy within the length limit in both languages", () => {
    const label = (name: string) => translate("en", "page.copyName", { name });
    expect(copyPage(page("a", []), label, counter()).name).toBe("Page (copy)");
    expect(translate("es", "page.copyName", { name: "Juegos" })).toBe("Juegos (copia)");
    const long = page("a", [], { name: "\u{1F600}".repeat(LIMITS.name) });
    const { name } = copyPage(long, label, counter());
    expect(charCount(name)).toBe(LIMITS.name);
    expect(name.endsWith(" (copy)")).toBe(true);
  });
});

describe("duplicating a button", () => {
  it("appends to an index based page while there is a cell", () => {
    const start = page("a", [button("x", { image: "f".repeat(64) })], { columns: 2, rows: 1 });
    const copy = copyButton(start.buttons[0], counter());
    const result = duplicateButton(start, "x", copy);
    expect(result.ok && result.page.buttons).toEqual([
      start.buttons[0],
      { ...start.buttons[0], id: "b-new1" },
    ]);
    if (!result.ok) return;
    expect(duplicateButton(result.page, "x", copy)).toEqual({ ok: false, reason: "room" });
  });

  it("takes the first free cell that fits its size", () => {
    const big = button("x", { x: 0, y: 0, w: 2, h: 2 });
    const start = page("a", [big]);
    const result = duplicateButton(start, "x", copyButton(big, counter()));
    expect(result.ok && result.page.buttons[1]).toMatchObject({ x: 2, y: 0, w: 2, h: 2 });
    const full = duplicateButton(page("a", [big], { columns: 3 }), "x", button("y"));
    expect(full).toEqual({ ok: false, reason: "room" });
  });

  it("respects the element limit", () => {
    const many = Array.from({ length: MAX_ELEMENTS }, (_, i) =>
      button(`b${i}`, { x: i % 12, y: Math.floor(i / 12), w: 1, h: 1 }),
    );
    const start = page("a", many, { columns: 12, rows: 12 });
    expect(duplicateButton(start, "b0", button("y"))).toEqual({ ok: false, reason: "count" });
  });

  it("renews the ids of a folder", () => {
    const original = tree().buttons[0];
    const copy = copyButton(original, counter());
    const [in1, in2] = folderPages(copy);
    expect(in1.id).not.toBe("in1");
    expect(target(in1.buttons[0])).toBe("top");
    expect(target(in1.buttons[1])).toBe(in2.id);
  });
});

describe("duplicating a macro button that asks for confirmation", () => {
  const source = button("m", {
    confirm: true,
    action: {
      kind: "macro",
      steps: [
        { kind: "keys", combo: ["win", "r"] },
        { kind: "delay", ms: 500 },
        { kind: "text", text: "calc" },
      ],
    },
  });

  it("keeps the steps and the confirmation in a copy of the button or its page", () => {
    const copies = [
      copyButton(source, counter()),
      copyPage(page("a", [source]), (name) => name, counter()).buttons[0],
    ];
    for (const copy of copies) {
      expect(copy).toEqual({ ...source, id: copy.id });
      expect(copy.id).not.toBe(source.id);
      expect(copy.action).not.toBe(source.action);
    }
  });
});
