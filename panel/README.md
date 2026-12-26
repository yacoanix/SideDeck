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
  unit).
- `themes.css`: the instrument themes. Gradients and patterns only on parts that never move.
- `indicators.js`: builds the display-only widgets (needle, ring, leds, number, text, bar, graph,
  cores, limits). The static face is built once; a tick only moves transforms and dash offsets,
  toggles classes and writes text that changed.
- `panel.js`: connection, navigation, folders, buttons, automatic page switching, pixel shift and power
  handling.

Display settings live in `SDCore.SETTINGS` (animation 1 s linear, rolling numbers capped at 30 fps
(the Android app renders at 20 fps, which limits them further), EMA alpha 0.5); they are constants for now and the knobs a settings screen would turn.
