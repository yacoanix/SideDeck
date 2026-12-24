/** Modules of blank margin the QR specification asks for around the symbol. */
export const QUIET_ZONE = 4;

/**
 * SVG geometry of a QR matrix (one string per row, `1` = dark): a path with one rectangle per
 * horizontal run of dark modules, in module units, offset by the quiet zone.
 */
export function qrShape(rows: string[]): { size: number; path: string } {
  let path = "";
  rows.forEach((row, y) => {
    for (const run of row.matchAll(/1+/g)) {
      const width = run[0].length;
      path += `M${run.index + QUIET_ZONE} ${y + QUIET_ZONE}h${width}v1h-${width}z`;
    }
  });
  return { size: rows.length + 2 * QUIET_ZONE, path };
}
