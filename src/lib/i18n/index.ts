import { en, type MessageKey } from "./en";
import { es } from "./es";

export type Locale = "en" | "es";
export type { MessageKey };

const catalogs: Record<Locale, Record<MessageKey, string>> = { en, es };

/** Picks `es` for Spanish locales and `en` otherwise. */
export function detectLocale(language: string | undefined): Locale {
  return language?.toLowerCase().startsWith("es") ? "es" : "en";
}

/** Replaces `{name}` placeholders. */
export function format(template: string, params: Record<string, string | number> = {}): string {
  return template.replace(/\{(\w+)\}/g, (match, name: string) =>
    name in params ? String(params[name]) : match,
  );
}

/** Translates a key for the given locale. */
export function translate(
  locale: Locale,
  key: MessageKey,
  params?: Record<string, string | number>,
): string {
  return format(catalogs[locale][key], params);
}

export const locale: Locale = detectLocale(
  typeof navigator === "undefined" ? undefined : navigator.language,
);

/** Translates a key for the browser's locale. */
export function t(key: MessageKey, params?: Record<string, string | number>): string {
  return translate(locale, key, params);
}
