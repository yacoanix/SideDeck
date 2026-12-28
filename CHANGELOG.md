# Changelog

All notable changes to this project are documented in this file.
The format follows [Keep a Changelog](https://keepachangelog.com/) and the project uses [SemVer](https://semver.org/).

## [0.1.0-beta.8] - 2026-12-28

### Features

- **editor**: Redesign the devices tab around device cards (#86)

### Performance

- **panel**: Draw fewer frames and save power when losing charge (#87)

## [0.1.0-beta.7] - 2026-12-28

### Features

- **theme**: Use the icon green as the app accent (#81)
- **editor**: Autosave everything and split settings in sections (#82)
- **android**: Wake the tablet over wi-fi after the unlock (#83)

## [0.1.0-beta.6] - 2026-12-27

### Bug Fixes

- **editor**: Show update check results next to the button (#77)
- **android**: Draw page changes at the full frame rate (#78)

## [0.1.0-beta.5] - 2026-12-27

### Bug Fixes

- **sensors**: Detect the windows lock screen from session state (#74)

## [0.1.0-beta.4] - 2026-12-27

### Bug Fixes

- **core**: Wake the tablet again when the pc is unlocked (#71)

## [0.1.0-beta.3] - 2026-12-27

### Features

- **panel**: Add oscilloscope and tube monitor themes (#68)

### Performance

- **panel**: Make the sensors page cheaper to animate (#66)

### Maintenance

- **deps**: Update dependencies and move to sveltekit 3 (#67)

## [0.1.0-beta.2] - 2026-12-26

### Features

- **sensors**: Read AMD and Intel GPUs through Windows (experimental: load and video memory, plus temperature, fan and clocks where the driver reports them) (#63)

## [0.1.0-beta.1] - 2026-12-26

First public release, an open beta. Expect rough edges and breaking changes.

### Highlights

- **Sensor screen** for an old Android phone or tablet: NVIDIA GPU, CPU, RAM and in-game FPS, as analog gauges and other indicators with themes.
- **Programmable button pages:** programs, keyboard shortcuts, media keys, volume, sound output, typed text, power actions, macros and folders, with your own images or bundled icons.
- **Editor on the PC** with an editable grid and live preview, automatic pages per program or game, and backup and import. English and Spanish.
- **USB and Wi-Fi** connection with TLS, certificate pinning and pairing by code or QR.
- **Burn-in protection** and adjustable tablet brightness.
- **Updates from the PC app** for later releases.

### Experimental and known limits

- Intel CPU temperature and power have never been tried on Intel hardware.
- AMD and Intel GPUs are not read natively; MSI Afterburner or LibreHardwareMonitor can be used instead.
- The installer is not Authenticode-signed, so Windows SmartScreen warns and some antivirus tools may flag it. Check your download against `SHA256SUMS.txt`.
- USB mode needs Android SDK Platform-Tools (`adb`) on the PC.

How to install and connect: [README](https://github.com/yacoanix/SideDeck#readme).

