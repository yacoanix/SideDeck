#!/usr/bin/env node
// Vendors the SideDeck icon pack: a curated subset of the Tabler Icons outline set (MIT).
// Usage: npm pack @tabler/icons@<version> somewhere outside the repo, extract it, then
//   node scripts/vendor-tabler-icons.mjs <path to the extracted "package" folder>
// Writes src-tauri/assets/tabler-icons.json (icons, search tags and the license text).
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const NAMES = `
player-play player-pause player-stop player-record player-track-next player-track-prev
player-skip-forward player-skip-back arrows-shuffle repeat music playlist headphones radio
movie video video-off cast
volume volume-2 volume-3 volume-off microphone microphone-off
apps app-window terminal-2 code settings adjustments tool calculator calendar clock alarm
note notes file file-text clipboard copy cut scissors pencil trash search mail message
messages phone bell users user
folder folder-open folder-plus download upload cloud database device-floppy
power lock lock-open logout login reload refresh moon sun zzz plug battery
camera camera-off screenshot photo aperture
browser world world-www link external-link home star heart bookmark
brand-chrome brand-firefox brand-edge brand-discord brand-spotify brand-steam brand-twitch
brand-youtube brand-github brand-windows
device-gamepad device-gamepad-2 device-desktop device-laptop device-tv device-mobile
keyboard mouse cpu wifi bluetooth network broadcast rocket trophy sword dice
arrow-up arrow-down arrow-left arrow-right arrow-back-up arrow-forward-up chevron-up
chevron-down chevron-left chevron-right arrows-maximize arrows-minimize
maximize minimize window-maximize window-minimize layout-grid
eye eye-off bolt flame activity gauge temperature check x plus minus menu-2 dots
info-circle alert-triangle printer send share qrcode
`
  .split(/\s+/)
  .filter(Boolean)
  .sort();

const source = process.argv[2];
if (!source) {
  console.error('usage: node scripts/vendor-tabler-icons.mjs <extracted "package" folder>');
  process.exit(2);
}
const { version } = JSON.parse(readFileSync(join(source, "package.json"), "utf8"));
const meta = JSON.parse(readFileSync(join(source, "icons.json"), "utf8"));

const icons = NAMES.map((name) => {
  const svg = readFileSync(join(source, "icons", "outline", `${name}.svg`), "utf8")
    .replace(/\s*class="[^"]*"/, "")
    .replace(/\s*<path stroke="none" d="M0 0h24v24H0z" fill="none"\s*\/>/, "")
    .replace(/\s*\n\s*/g, " ")
    .replace(/> </g, "><")
    .trim();
  return { name, tags: (meta[name]?.tags ?? []).map(String), svg };
});

const out = {
  source: `@tabler/icons ${version} (https://github.com/tabler/tabler-icons)`,
  license: readFileSync(join(source, "LICENSE"), "utf8").replace(/\r\n/g, "\n"),
  icons,
};
const root = join(dirname(fileURLToPath(import.meta.url)), "..");
writeFileSync(
  join(root, "src-tauri", "assets", "tabler-icons.json"),
  `${JSON.stringify(out, null, 1)}\n`,
);
console.log(`${icons.length} icons from @tabler/icons ${version}`);
