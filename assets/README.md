# Brand assets

Source artwork for SideDeck. `placeholder-icon.svg` is a provisional icon (dark rounded square with
a 3x3 grid of green keys) used until the final logos are delivered.

## Logos to provide (SVG)

| File (suggested)              | Description                                                                                                                                         |
| ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `logo-icon.svg`               | Main square app icon (full colour, with background).                                                                                                |
| `logo-mono.svg`               | Monochrome simplified mark, legible at 16-24 px (tray icon, favicon).                                                                               |
| `logo-android-foreground.svg` | Android adaptive icon foreground. Keep the artwork inside the central 66% safe zone; transparent background. Also give the background colour (hex). |
| `logo-horizontal.svg`         | Horizontal logotype (mark + name) for the README and the website.                                                                                   |

## Generated from them

- `src-tauri/icons/*` (PNG sizes, `icon.ico`, `icon.icns`) via `pnpm tauri icon` from the main icon.
- Tray icon (light/dark variants) and `static/favicon.png` from the monochrome mark.
- Android: `mipmap-*` launcher icons, adaptive icon layers (`ic_launcher_foreground`, background colour), Play-style 512 px icon.
- README header images and social preview (1280x640) from the horizontal logotype.
