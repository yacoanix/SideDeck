# Brand assets

Artwork for SideDeck. The SVGs in `source/` are the single source of truth; everything else is
generated from them.

## Source files

| File                               | Description                                                                              |
| ---------------------------------- | ---------------------------------------------------------------------------------------- |
| `source/original/*.svg`            | Untouched files as delivered (full-canvas background rect, live `<text>`). Never edited. |
| `source/icon.svg`                  | Main colour icon, 1024x1024, transparent background.                                     |
| `source/icon-mono.svg`             | Black single-ink glyph (tray icons, Android monochrome layer).                           |
| `source/android-foreground.svg`    | Same symbol scaled to 0.65 for the Android adaptive icon 66% safe zone.                  |
| `source/logo-horizontal-dark.svg`  | Horizontal logo 2048x640 for dark backgrounds. Text outlined to paths, transparent.      |
| `source/logo-horizontal-light.svg` | Horizontal logo 2048x640 for light backgrounds. Text outlined to paths, transparent.     |

`logo-horizontal-dark.svg` / `logo-horizontal-light.svg` in this folder are copies used by the READMEs.

## Regenerate

```
pnpm icons
```

`scripts/generate-icons.mjs` rebuilds the cleaned sources from `source/original/` (removes the
background rect, converts the text to outlines) and then renders:

- `src-tauri/icons/` (via `pnpm tauri icon`; android/ios folders are removed) and
  `src-tauri/icons/tray/tray-{light,dark}.png|.ico`
- `static/favicon.png`, `panel/icons/*` and `panel/manifest.webmanifest`
- `android/app/src/main/res/` adaptive icon (foreground, monochrome, background colour) and legacy
  launcher icons
- `assets/social-preview.png` (1280x640)

## Font

The logo text is outlined from **Space Grotesk Bold (700)**, stored in `fonts/SpaceGrotesk-Bold.ttf`
and licensed under the SIL Open Font License 1.1 (`fonts/SpaceGrotesk-OFL.txt`).
Source: https://github.com/floriankarsten/space-grotesk

## GitHub social preview

`assets/social-preview.png` must be uploaded manually in the repository **Settings > General >
Social preview**; GitHub does not read it from the repo.
