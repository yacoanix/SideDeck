#!/usr/bin/env node
// Regenerates every derived brand asset from the SVG sources. Run with `pnpm icons`.
//
//   assets/source/original/*.svg  untouched files as delivered (never edited)
//   assets/source/*.svg           cleaned: no background rect, logo text outlined (step 1)
//   everything else               rendered from assets/source/*.svg (step 2)
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { Resvg } from "@resvg/resvg-js";
import opentype from "opentype.js";
import pngToIco from "png-to-ico";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const p = (...parts) => join(root, ...parts);
const SRC = p("assets", "source");
const BG = "#0b0f0d";

const read = (f) => readFileSync(f, "utf8");
const write = (f, data) => {
  mkdirSync(dirname(f), { recursive: true });
  writeFileSync(f, data);
};

// ---- step 1: clean sources ------------------------------------------------

const BG_RECT = /^\s*<rect width="\d+" height="\d+" fill="#[0-9a-fA-F]{6}"\s*\/>\s*\r?\n/m;

function stripBackground(svg, name) {
  if (!BG_RECT.test(svg)) throw new Error(`${name}: background rect not found`);
  return svg.replace(BG_RECT, "");
}

const fontFile = readFileSync(p("assets", "fonts", "SpaceGrotesk-Bold.ttf"));
const font = opentype.parse(
  fontFile.buffer.slice(fontFile.byteOffset, fontFile.byteOffset + fontFile.byteLength),
);

/** Replace the live <text> with <path> outlines (same x/y, size, letter spacing, colours). */
function outlineText(svg, name) {
  const re = /<text\b([^>]*)>([\s\S]*?)<\/text>/;
  const m = svg.match(re);
  if (!m) throw new Error(`${name}: <text> not found`);
  const attr = (k) => Number(m[1].match(new RegExp(`\\b${k}="([^"]+)"`))[1]);
  const [x, y, size, spacing] = [attr("x"), attr("y"), attr("font-size"), attr("letter-spacing")];
  const opts = { kerning: true, letterSpacing: spacing / size }; // letterSpacing is in em
  let cursor = x;
  const paths = [];
  for (const t of m[2].matchAll(/<tspan fill="([^"]+)">([^<]*)<\/tspan>/g)) {
    const [, fill, text] = t;
    const d = font.getPath(text, cursor, y, size, opts).toPathData(2);
    paths.push(`<path fill="${fill}" d="${d}" />`);
    cursor += font.getAdvanceWidth(text, size, opts);
  }
  if (paths.length === 0) throw new Error(`${name}: no <tspan> found`);
  return svg.replace(re, `<g aria-label="SideDeck">\n    ${paths.join("\n    ")}\n  </g>`);
}

const names = [
  "icon",
  "icon-mono",
  "android-foreground",
  "logo-horizontal-dark",
  "logo-horizontal-light",
];
for (const n of names) {
  let svg = stripBackground(read(join(SRC, "original", `${n}.svg`)), n);
  if (n.startsWith("logo-")) svg = outlineText(svg, n);
  write(join(SRC, `${n}.svg`), svg);
}
// README banners (GitHub renders SVG <picture> sources)
for (const n of ["logo-horizontal-dark", "logo-horizontal-light"]) {
  copyFileSync(join(SRC, `${n}.svg`), p("assets", `${n}.svg`));
}

// ---- step 2: derived assets -----------------------------------------------

const src = (n) => read(join(SRC, `${n}.svg`));
const inner = (svg) => svg.replace(/^[\s\S]*?<svg\b[^>]*>/, "").replace(/<\/svg>\s*$/, "");
const png = (svg, width) =>
  new Resvg(svg, { fitTo: { mode: "width", value: width }, font: { loadSystemFonts: false } })
    .render()
    .asPng();

/** Square canvas of `size` units: optional background shape, symbol (1024 box) scaled and centred. */
function squareSvg(name, { scale = 1, bg, radius = 0, recolor } = {}) {
  let body = inner(src(name));
  if (recolor) body = body.replaceAll("#000000", recolor);
  const bgShape = bg ? `<rect width="1024" height="1024" rx="${radius}" fill="${bg}"/>` : "";
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024">${bgShape}<g transform="translate(512 512) scale(${scale}) translate(-512 -512)">${body}</g></svg>`;
}

const out = (rel, buf) => write(p(...rel.split("/")), buf);

// Tauri icon set (png, ico, icns, Windows Store logos)
const mainPng = join(SRC, ".icon-1024.png");
writeFileSync(mainPng, png(squareSvg("icon"), 1024));
rmSync(p("src-tauri", "icons"), { recursive: true, force: true });
const tauri = spawnSync(
  process.execPath,
  [
    p("node_modules", "@tauri-apps", "cli", "tauri.js"),
    "icon",
    mainPng,
    "-o",
    p("src-tauri", "icons"),
  ],
  {
    cwd: root,
    stdio: "inherit",
  },
);
rmSync(mainPng, { force: true });
if (tauri.status !== 0) throw new Error("pnpm tauri icon failed");
for (const d of ["android", "ios"])
  rmSync(p("src-tauri", "icons", d), { recursive: true, force: true });

// Tray icons (monochrome glyph; light = white glyph for dark taskbars)
const TRAY_SIZES = [16, 20, 24, 32, 48, 64];
for (const [variant, color] of [
  ["light", "#ffffff"],
  ["dark", "#000000"],
]) {
  const svg = squareSvg("icon-mono", { recolor: color });
  out(`src-tauri/icons/tray/tray-${variant}.png`, png(svg, 32));
  out(
    `src-tauri/icons/tray/tray-${variant}.ico`,
    await pngToIco(TRAY_SIZES.map((s) => png(svg, s))),
  );
}

// Web: favicon + panel PWA icons. Opaque dark plate, symbol inside the 80% maskable safe zone.
out("static/favicon.png", png(squareSvg("icon"), 32));
out("panel/icons/favicon-32.png", png(squareSvg("icon"), 32));
const plate = squareSvg("icon", { scale: 0.8, bg: BG });
out("panel/icons/icon-192.png", png(plate, 192));
out("panel/icons/icon-512.png", png(plate, 512));
out("panel/icons/apple-touch-icon.png", png(plate, 180));
out(
  "panel/manifest.webmanifest",
  JSON.stringify(
    {
      name: "SideDeck",
      short_name: "SideDeck",
      start_url: "./",
      display: "fullscreen",
      orientation: "landscape",
      background_color: BG,
      theme_color: BG,
      icons: [
        { src: "icons/icon-192.png", sizes: "192x192", type: "image/png", purpose: "any maskable" },
        { src: "icons/icon-512.png", sizes: "512x512", type: "image/png", purpose: "any maskable" },
      ],
    },
    null,
    2,
  ) + "\n",
);

// Android: adaptive icon (108 dp canvas, content in the 66% safe zone) + legacy launcher icons
const res = "android/app/src/main/res";
const DENSITIES = {
  mdpi: [108, 48],
  hdpi: [162, 72],
  xhdpi: [216, 96],
  xxhdpi: [324, 144],
  xxxhdpi: [432, 192],
};
const fg = squareSvg("android-foreground");
// android-foreground.svg draws the symbol at 0.65; icon-mono.svg at 0.95 -> rescale to match.
const mono = squareSvg("icon-mono", { scale: 0.65 / 0.95 });
for (const [d, [adaptive, legacy]] of Object.entries(DENSITIES)) {
  out(`${res}/mipmap-${d}/ic_launcher_foreground.png`, png(fg, adaptive));
  out(`${res}/mipmap-${d}/ic_launcher_monochrome.png`, png(mono, adaptive));
  const legacySvg = squareSvg("icon", { scale: 0.85, bg: BG, radius: 224 });
  out(`${res}/mipmap-${d}/ic_launcher.png`, png(legacySvg, legacy));
  out(
    `${res}/mipmap-${d}/ic_launcher_round.png`,
    png(squareSvg("icon", { scale: 0.8, bg: BG, radius: 512 }), legacy),
  );
}
const adaptiveXml = `<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@color/ic_launcher_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
    <monochrome android:drawable="@mipmap/ic_launcher_monochrome" />
</adaptive-icon>
`;
out(`${res}/mipmap-anydpi-v26/ic_launcher.xml`, adaptiveXml);
out(`${res}/mipmap-anydpi-v26/ic_launcher_round.xml`, adaptiveXml);
out(
  `${res}/values/ic_launcher_background.xml`,
  `<?xml version="1.0" encoding="utf-8"?>
<resources>
    <color name="ic_launcher_background">${BG}</color>
</resources>
`,
);

// GitHub social preview (1280x640): dark logo centred on the brand background.
{
  const s = 0.55;
  const w = 2048 * s;
  const h = 640 * s;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 640"><rect width="1280" height="640" fill="${BG}"/><g transform="translate(${(1280 - w) / 2} ${(640 - h) / 2}) scale(${s})">${inner(src("logo-horizontal-dark"))}</g></svg>`;
  out("assets/social-preview.png", png(svg, 1280));
}

console.log("Brand assets regenerated.");
