<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-horizontal-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/logo-horizontal-light.svg" />
    <img alt="SideDeck" src="assets/logo-horizontal-light.svg" width="480" />
  </picture>
</p>

Turn an old Android phone or tablet into a companion for your Windows PC: a **sensor screen**
(GPU, CPU, RAM, FPS) and **Stream-Deck-style pages of programmable buttons**.

> **Status: early development (pre-alpha).** Nothing is usable yet. Expect breaking changes.

## Planned features

- Sensor screen with GPU / CPU / RAM / FPS, read by SideDeck itself (NVML, Windows counters) and
  optionally completed from LibreHardwareMonitor, MSI Afterburner and RivaTuner (no kernel drivers,
  no admin rights).
- Pages of buttons: launch programs, send keyboard shortcuts and media keys, and more.
- Connect over USB (`adb reverse`) or Wi-Fi (pairing code, TLS with pinning).
- Tray app plus an editor window on the PC; a thin Android app that just shows the panel.
- Burn-in protection for OLED/AMOLED and static layouts: pixel shift, screen off when the PC is
  off, locked or disconnected, optional screensaver.
- Lightweight panel that runs on old hardware.

## Security model (brief)

The device can only ask "press button `<id>`". Everything that runs is defined in the PC's local
config. The server listens on localhost by default, a token is always required (even over USB),
Wi-Fi uses TLS with certificate pinning, `Origin`/`Host` are checked, and nothing needs drivers or
administrator rights. Details in [SECURITY.md](SECURITY.md) and [docs/architecture.md](docs/architecture.md).

## Repository layout

`src/` editor UI, `src-tauri/` Rust app, `panel/` tablet panel, `android/` Android app, `docs/`, `assets/`.

## Development

```bash
pnpm install
pnpm tauri dev
```

See [CONTRIBUTING.md](CONTRIBUTING.md). Contributions require signing the [CLA](CLA.md).

## License

[GPL-3.0-only](LICENSE).
