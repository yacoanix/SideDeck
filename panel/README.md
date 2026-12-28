# SideDeck panel

The tablet panel: plain HTML, CSS and JavaScript, **no framework**. It is served by the PC app
(never bundled in the Android app) and shown fullscreen by the thin Android launcher.

Constraints:

- Target device: a 2021 Cortex-A53 tablet with 3 GB RAM. Keep the DOM small, avoid heavy
  animations, no large dependencies.
- The panel can only ask the PC to "press button <id>". It never sends commands, paths or arguments.
- The panel never stores the token and has no pairing form: the Android app pairs natively and hands the token
  over through `window.SideDeck.getToken()`, only while the page is the pinned origin.
- Burn-in protection (pixel shift, black screen while the PC is locked, keeping the screen on for only
  10 minutes without a connection, optional screensaver) lives here.

Files:

- `core.js`: pure logic (sensor id to snapshot value table, EMA smoothing, rolling counters, grid
  placement, number sizing, strings). No DOM; unit-tested from `src/lib/panel/core.test.ts`.
- `faces.js`: the dial face of each instrument theme, drawn from the indicator data (range, zones,
  unit), and the stroke digits of the two tube themes.
- `themes.css`: the instrument themes. Gradients and patterns only on parts that never move.
- `indicators.js`: builds the display-only widgets (needle, ring, leds, number, text, bar, graph,
  cores, limits). The static face is built once; a tick only moves transforms and dash offsets,
  toggles classes and writes text that changed.
- `panel.js`: connection, navigation, folders, buttons, automatic page switching, pixel shift and power
  handling.

Frames are what costs CPU on the tablet (see "Render cost" in `docs/device-testing.md`), so:

- A needle, bar or ring only moves when the change is at least one device pixel. The comparison is
  with what is on screen, never with the last sample, so slow drifts add up and no error builds up.
  The pixel size is measured once per layout (`calibrate`, called from `fitAll`).
- A number only rolls when its text changes, and the roll loop ends as soon as the text reads like
  the target.
- A change of 16 pixels (or digits) or less is not animated on every frame: it is written in 1, 2,
  4, 8 or 16 steps of about one pixel each, on one shared timer, so different elements change in the
  same frames (`stepsFor` and `makeStepper` in `core.js`). Longer moves use the CSS transition or the
  rolling loop. The "smooth" mode keeps its curve.
- Power saving (`SideDeckPanel.setPowerSaving`, asked for by the Android app) writes every change in
  at most ten steps a second. Page slides are not affected.
- Cards clip with `clip-path`, not with `overflow: hidden`: a rounded clip around the animating
  bar tracks costs an extra GPU pass per card and frame. Check the GPU cost on the tablet before
  nesting rounded clips around anything that animates.

The tube themes, `scope` (oscilloscope) and `crt` (tube monitor), draw their big figures as SVG
strokes (no font file, and no blur: the bloom is a wide faint path under a thin one). Only digits
and `. : - /` are strokes; units, names and text sensors stay ordinary text. Indicators take a
channel colour from their sensor (`g-cpu`, `g-fps`, `g-ram`, `g-vram`), which a custom colour
overrides. Scanlines and glass are painted with the parts they cover, never as a screen overlay.

Display settings live in `SDCore.SETTINGS` (animation 1 s linear, rolling numbers capped at 30 fps
(the Android app renders at 20 fps, which limits them further), EMA alpha 0.5); they are constants for now and the knobs a settings screen would turn.
