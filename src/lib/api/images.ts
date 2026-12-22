import { invoke } from "@tauri-apps/api/core";

/** One icon of the bundled pack (an outline SVG drawn with `currentColor`). */
export interface PackIcon {
  name: string;
  tags: string[];
  svg: string;
}

/** Opens the native file dialog, converts and stores the picture; resolves to its id or null. */
export function importImageFile(): Promise<string | null> {
  return invoke<string | null>("import_image_file");
}

/** Stores the icon of a local `.exe` (full path) and resolves to its id. */
export function importExeIcon(path: string): Promise<string> {
  return invoke<string>("import_exe_icon", { path });
}

/** Stores a pack icon drawn in `color` (`#rgb` or `#rrggbb`) and resolves to its id. */
export function importPackIcon(name: string, color: string): Promise<string> {
  return invoke<string>("import_pack_icon", { name, color });
}

export function iconPack(): Promise<PackIcon[]> {
  return invoke<PackIcon[]>("icon_pack");
}

const cache = new Map<string, string>();

/** The stored picture as a `data:` URI, or null when it is missing. Ids are content hashes, so
 * a found picture never changes and is cached. */
export async function imageUri(id: string): Promise<string | null> {
  const hit = cache.get(id);
  if (hit) return hit;
  const data = await invoke<string | null>("get_image", { id });
  if (!data) return null;
  const uri = `data:image/png;base64,${data}`;
  cache.set(id, uri);
  return uri;
}
