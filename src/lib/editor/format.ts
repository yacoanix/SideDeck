/** Formats the day of a Unix timestamp in seconds. */
export function formatDate(seconds: number, locale?: string): string {
  return new Date(seconds * 1000).toLocaleDateString(locale, { dateStyle: "medium" });
}

/** Formats a Unix timestamp in seconds for the device list. */
export function formatTimestamp(seconds: number, locale?: string): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return "-";
  return new Date(seconds * 1000).toLocaleString(locale, {
    dateStyle: "medium",
    timeStyle: "short",
  });
}
