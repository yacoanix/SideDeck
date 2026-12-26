import type { PackIcon } from "../api/images";

/** Whether a launch target names a program whose icon can be used. */
export function isProgramPath(target: string): boolean {
  return /^[A-Za-z]:[\\/].*\.exe$/i.test(target);
}

/** Icons whose name or tags contain every word of the query. */
export function searchIcons(icons: readonly PackIcon[], query: string): PackIcon[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return icons.filter((icon) => {
    const haystack = [icon.name, ...icon.tags].join(" ").toLowerCase();
    return words.every((word) => haystack.includes(word));
  });
}

/** The icon as a `data:` URI drawn in `color`, for an `<img>`. */
export function previewUri(svg: string, color: string): string {
  return `data:image/svg+xml,${encodeURIComponent(svg.replaceAll("currentColor", color))}`;
}
