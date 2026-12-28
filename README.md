<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-horizontal-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/logo-horizontal-light.svg" />
    <img alt="SideDeck" src="assets/logo-horizontal-light.svg" width="480" />
  </picture>
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: GPL-3.0-only" src="https://img.shields.io/badge/license-GPL--3.0--only-blue" /></a>
  <a href="https://github.com/yacoanix/SideDeck/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/yacoanix/SideDeck?include_prereleases&amp;sort=semver&amp;filter=v*&amp;label=release" /></a>
  <a href="https://github.com/yacoanix/SideDeck/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/yacoanix/SideDeck/ci.yml?branch=develop&amp;label=CI" /></a>
  <img alt="Platform: Windows 10/11 and Android" src="https://img.shields.io/badge/platform-Windows%2010%2F11%20%7C%20Android-lightgrey" />
</p>

<p align="center">English | <a href="README.es.md">Español</a></p>

Turn an old Android phone or tablet into a companion for your Windows PC: a **live sensor screen**
and **Stream-Deck-style pages of programmable buttons**.

## Status

**Open beta** (`0.1.0-beta.x`). Usable for testing, but expect breaking changes and rough edges.
Please [report problems](https://github.com/yacoanix/SideDeck/issues); security problems go
[privately](SECURITY.md).

## Download and install

Get the files from the [Releases page](https://github.com/yacoanix/SideDeck/releases) (betas are
marked "Pre-release"; the entry called "Updater feed" is not a download):

- `SideDeck_<version>_x64-setup.exe` for the PC (64-bit Windows 10 or 11).
- `SideDeck-<version>.apk` for the phone or tablet (Android 8.0 or later).
- `SHA256SUMS.txt` to check them.

**Check the download** in PowerShell and compare the result with the line for that file in
`SHA256SUMS.txt` (upper or lower case does not matter):

```powershell
Get-FileHash .\SideDeck_<version>_x64-setup.exe -Algorithm SHA256
```

**PC.** The installer has no Authenticode signature, so Windows SmartScreen warns about an unknown
publisher and some antivirus tools may flag it. Once the checksum matches, choose **More info >
Run anyway**. Keep your antivirus on; if it blocks the file, report it in an issue.

The installer is for all users of the PC: it asks for administrator permission and installs under
Program Files (no other location, because the sensor service runs from there). It installs
SideDeck, its sensor service and, on CPUs the service can read, the official
[PawnIO](https://pawnio.eu) setup. Uninstalling SideDeck removes the service and keeps PawnIO, which
other programs may use.

**Tablet.** Download the APK on the device, open it and allow your browser or file manager to
**install unknown apps** when Android asks. Then [connect it](#connecting-the-tablet). The PC app
updates itself when you ask it to; to update the Android app, install the newer APK over it.

### What works today

- **Sensor screen** with GPU, CPU and RAM, read natively by SideDeck with no external program:
  NVIDIA GPU through NVML (the library shipped with the display driver), AMD and Intel GPUs through
  Windows' own GPU statistics (experimental), per-thread CPU load and
  clock, and RAM.
- **Button pages** on the tablet, edited in the PC app: launch programs, send keyboard shortcuts,
  media keys, microphone mute, a fixed volume, switching the sound output, typed text, lock/sleep/restart/shut down, macros, folders and page
  links, with an optional second tap to confirm.
- **Backup and duplicate:** export your pages, images and panel appearance to a file, import it
  after checking everything its buttons would do (with undo), and duplicate buttons and pages.
- **Automatic pages:** the tablet shows a page of your choice while a given program, or any game,
  is in front on the PC, and goes back afterwards.
- **Tray app plus editor window** on the PC (pages, buttons, devices, pairing, settings; English
  and Spanish).
- **USB mode** through `adb reverse`, with TLS, certificate pinning and a token that only the
  native Android app can read.
- **Wi-Fi mode** with TLS, certificate pinning, a pairing code and automatic discovery. It only
  runs on networks Windows classifies as Private.
- **Burn-in protection:** pixel shift is always on, the panel goes black (and the backlight dims)
  while the PC is locked; without a connection it shows a message and stops keeping the screen on
  after 10 minutes; and the app asks whether the screen is OLED/AMOLED so
  the warning is shown only for those.
- **Tablet brightness:** the device's own, or a fixed level chosen on the PC while SideDeck is shown.
- A lightweight panel (plain HTML/CSS/JS) meant for old hardware.
- **Car-style analog gauges** and other indicators (ring, LEDs, number, chart), with themes.
- An **editable panel**: pages are grids that mix buttons and indicators, with a live preview.
- **Images on buttons:** your own picture or SVG, a program's icon or a bundled icon pack.
- **In-app updates** of the PC app, started by you.
- **CPU temperature, power and in-game FPS** from SideDeck's own sensor service: CPU readings
  through the signed [PawnIO](https://pawnio.eu) driver (AMD; Intel is
  experimental) and FPS through Windows ETW events. The installer sets up the service and PawnIO.

### Experimental and known limits

- **Intel CPU temperature and power are experimental:** they have never been tried on Intel
  hardware. If you have an Intel PC, please open an issue with your CPU model and how the values
  compare with [HWiNFO](https://www.hwinfo.com) at idle and under load, also if they show `--`.
- **AMD and Intel GPU readings are experimental:** they have never been tried on that hardware.
  SideDeck shows load, VRAM and, where the driver reports them, temperature, fan speed (rpm) and
  clocks. Power in watts, fan percentage and limit reasons show `--`. MSI Afterburner and
  LibreHardwareMonitor remain optional: if you run one, its GPU values are used and SideDeck's own
  only fill the gaps. If you have one of these GPUs, please open an issue with its model and how
  the values compare with Task Manager. On laptops with two GPUs, reading every second may keep the
  discrete one awake; this has not been measured.
- The Android app has been tested on a Samsung Galaxy Tab A7 Lite; other devices may behave
  differently.
- Neither the installer nor SideDeck's own programs are Authenticode-signed (see
  [Download and install](#download-and-install)).

## Connecting the tablet

### USB (recommended)

1. On the PC, unzip Google's [SDK Platform-Tools](https://developer.android.com/tools/releases/platform-tools)
   and add its folder to `PATH` (not needed if you already have the Android SDK), then restart SideDeck.
2. On the tablet, enable Developer options and turn on **USB debugging**.
3. Connect the cable and accept the authorization prompt for your PC.
4. In the editor's **Devices** tab press **Add device**, then scan the QR shown with it ("Scan QR" in the app) or type the
   code on the tablet.

To have the tablet turn on and open SideDeck by itself when it is connected, turn on **Turn on the device and
open SideDeck when it is connected** in the editor settings, plus **Start with Windows** to get it when the PC
starts. It removes a swipe lock but never skips a PIN, pattern or password.

Security note: authorizing USB debugging gives that PC broad access to the device. Only authorize
your own PC. Android also revokes these authorizations after about 7 days unless you turn on
**Disable adb authorization timeout** in Developer options (the name varies by vendor).

### Wi-Fi

No Developer options needed. The PC's network must be set to **Private** in Windows. Turn on Wi-Fi mode in the
editor, press **Add device** in the **Devices** tab, then scan the QR it shows ("Scan QR" in the app) or type the
code on the tablet. When typing it, the tablet checks the certificate
fingerprint of the PC before trusting it; compare it with the one shown in the editor. One scan pairs
both USB and Wi-Fi when both work at that moment.

The installer adds Windows Firewall rules for this (Private networks and the local subnet only).

## Security model (brief)

- The device can only ask "press button `<id>`". Everything that runs is defined in the PC's local
  config; the device never sends commands, paths or arguments.
- A token is always required, even over USB. Only its hash is stored on the PC.
- USB and Wi-Fi both use TLS with certificate pinning; `Origin` and `Host` are checked on every
  request and WebSocket upgrade.
- Wi-Fi is limited to Private networks and private addresses; pairing codes expire and are
  rate-limited.
- The app has no administrator rights, no shell plugin and minimal Tauri capabilities. The one
  privileged part is the separate sensor service, which only reads and takes no input, and uses
  PawnIO's signed driver.

Details in [SECURITY.md](SECURITY.md) and [docs/architecture.md](docs/architecture.md).

## Requirements

- Windows 10 or 11, 64-bit.
- An Android 8.0 or later phone or tablet.
- For USB mode, Android [SDK Platform-Tools](https://developer.android.com/tools/releases/platform-tools)
  (`adb`) on the PC. SideDeck does not include it.

## Build from source

You need [Node.js](https://nodejs.org), [pnpm](https://pnpm.io), [Rust](https://rustup.rs) and the
[Tauri 2 prerequisites](https://tauri.app/start/prerequisites/) for Windows.

```bash
pnpm install
pnpm tauri dev      # run the PC app
pnpm tauri build    # production build and installer
```

Bundling runs `scripts/prepare-bundle.mjs`, which builds the sensor service and downloads the pinned
PawnIO setup (checked by SHA-256 and publisher).

The Android app is a Gradle project in `android/`. Gradle needs `ANDROID_HOME` pointing to your
Android SDK; see [docs/device-testing.md](docs/device-testing.md) and
[android/README.md](android/README.md).

Repository layout: `src/` editor UI, `src-tauri/` Rust app, `panel/` tablet panel, `android/`
Android app, `docs/`, `assets/`.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md). Contributions require signing the [CLA](CLA.md).

## License

[GPL-3.0-only](LICENSE).

The installer includes the unmodified PawnIO setup by namazso (driver: GPL-2.0-or-later with its
exception; library: LGPL-2.1-or-later). Notices: `src-tauri/windows/licenses/`.

The icon pack is a subset of [Tabler Icons](https://github.com/tabler/tabler-icons) (MIT, Copyright (c) Paweł Kuna); its license text ships with the icons in `src-tauri/assets/tabler-icons.json`.
