import { describe, expect, it } from "vitest";
import { en } from "./en";
import { es } from "./es";
import { detectLocale, format, translate } from "./index";

describe("i18n", () => {
  it("keeps en and es in sync", () => {
    expect(Object.keys(es).sort()).toEqual(Object.keys(en).sort());
  });

  it("uses the same placeholders in both languages", () => {
    const placeholders = (text: string) => (text.match(/\{\w+\}/g) ?? []).sort();
    for (const key of Object.keys(en) as (keyof typeof en)[]) {
      expect(placeholders(es[key]), key).toEqual(placeholders(en[key]));
    }
  });

  it("has no empty messages", () => {
    for (const key of Object.keys(en) as (keyof typeof en)[]) {
      expect(en[key].length, key).toBeGreaterThan(0);
      expect(es[key].length, key).toBeGreaterThan(0);
    }
  });

  it("detects Spanish locales", () => {
    expect(detectLocale("es-ES")).toBe("es");
    expect(detectLocale("en-US")).toBe("en");
    expect(detectLocale(undefined)).toBe("en");
  });

  it("formats placeholders and keeps unknown ones", () => {
    expect(format("a {x} b {y}", { x: 1 })).toBe("a 1 b {y}");
    expect(translate("en", "pairing.expires", { time: "1:30" })).toBe("The code expires in 1:30");
    expect(translate("es", "pairing.expires", { time: "1:30" })).toBe("El código caduca en 1:30");
  });
});
