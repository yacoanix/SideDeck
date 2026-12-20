# SideDeck panel

The tablet panel: plain HTML, CSS and JavaScript, **no framework**. It is served by the PC app
(never bundled in the Android app) and shown fullscreen by the thin Android launcher.

Constraints:

- Target device: a 2021 Cortex-A53 tablet with 3 GB RAM. Keep the DOM small, avoid heavy
  animations, no large dependencies.
- The panel can only ask the PC to "press button <id>". It never sends commands, paths or arguments.
- The panel never stores the token and has no pairing form: the Android app pairs natively and hands the token
  over through `window.SideDeck.getToken()`, only while the page is the pinned origin.
- Burn-in protection (pixel shift, screen off when the PC is off/locked/disconnected, optional
  screensaver) lives here.
