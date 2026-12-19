# SideDeck architecture

## Components

- **PC app** (`src-tauri/`, Rust + Tauri 2): system tray, editor window, local HTTP/WebSocket server,
  sensor readers and action executor. Windows only.
- **Editor UI** (`src/`, Svelte 5 + TypeScript): edit pages, buttons, sensor layout and settings.
- **Panel** (`panel/`, plain HTML/CSS/JS): the screen shown on the tablet; served by the PC app.
  Must stay light (target: 2021 Cortex-A53 tablet, 3 GB RAM).
- **Android app** (`android/`, Kotlin): thin fullscreen WebView launcher that loads the panel.

## Connection

- **USB:** `adb reverse` maps a device port to the PC server, which stays bound to localhost.
- **Wi-Fi:** pairing code, then TLS with certificate pinning.
- A token is required in both cases. `Origin` and `Host` are validated.

## WebSocket protocol (sketch)

JSON messages over a single WebSocket, device to PC and PC to device:

| Direction | Message                                                     |
| --------- | ----------------------------------------------------------- |
| PC -> dev | `{"t":"layout", "pages":[...]}` pages and buttons to draw   |
| PC -> dev | `{"t":"sensors", "v":{...}}` sensor values (about 1 Hz)     |
| dev -> PC | `{"t":"press", "id":"<button-id>"}` the only action request |
| PC -> dev | `{"t":"ack", "id":"<button-id>", "ok":true}`                |
| PC -> dev | `{"t":"power", "screen":"on"\|"off"}` burn-in protection    |

The device never sends commands, paths or arguments; unknown ids are rejected.

## Security model (summary)

The device can only ask "press button `<id>`". Everything executed is defined in the PC's local
config. Localhost by default, token always (even over USB), TLS + pinning on Wi-Fi, `Origin`/`Host`
checks, no drivers, no admin rights. See [SECURITY.md](../SECURITY.md).

## Burn-in protection

Pixel shift always on; screen off when the PC is off, locked or the device is disconnected;
screensaver optional and off by default; a warning only for OLED/AMOLED screens.

## Data sources

### MSI Afterburner shared memory

Map name `MAHMSharedMemory`, opened read-only. All values little-endian.

Header:

| Offset | Type | Field                                                                    |
| ------ | ---- | ------------------------------------------------------------------------ |
| 0      | u32  | signature `0x4D41484D` ('MAHM'); `0xDEAD` = Afterburner is shutting down |
| 4      | u32  | version (`0x00020000` seen)                                              |
| 8      | u32  | headerSize (32)                                                          |
| 12     | u32  | numEntries                                                               |
| 16     | u32  | entrySize (1324)                                                         |
| 20     | i32  | time                                                                     |
| 24     | u32  | numGpuEntries                                                            |
| 28     | u32  | gpuEntrySize                                                             |

Entry `i` starts at `headerSize + i * entrySize`:

| Offset | Type      | Field                                              |
| ------ | --------- | -------------------------------------------------- |
| 0      | char[260] | srcName (ANSI)                                     |
| 260    | char[260] | srcUnits                                           |
| 520    | char[260] | localizedSrcName                                   |
| 780    | char[260] | localizedSrcUnits                                  |
| 1040   | char[260] | recommendedFormat                                  |
| 1300   | f32       | data (`FLT_MAX` = no data)                         |
| 1304   | f32       | minLimit                                           |
| 1308   | f32       | maxLimit                                           |
| 1312   | u32       | flags                                              |
| 1316   | u32       | gpu index (`0xFFFFFFFF` for aggregate CPU entries) |
| 1320   | u32       | srcId                                              |

Source names seen: `GPU temperature`, `GPU usage`, `FB usage`, `VID usage`, `BUS usage`,
`Memory usage` (VRAM, MB), `Core clock`, `Memory clock`, `Power` (W), `Fan speed`, `Fan speed 2`,
`Fan tachometer`, `Fan tachometer 2`, `Temp limit`, `Power limit`, `Voltage limit`, `No load limit`
(0/1 flags), `CPU temperature`, `CPU usage`, `CPU clock`, `CPU power`, `CPUn temperature/usage/clock/power`
(per thread, n = 1..16), `RAM usage` (MB), `Commit charge`. Unit strings are ANSI (the degree sign is `0xB0`).

### RivaTuner Statistics Server

FPS comes from the RTSS shared memory (read-only), alongside Afterburner.

## Keyboard actions (SendInput notes)

- Media and navigation keys need `KEYEVENTF_EXTENDEDKEY`: VK `0x21-0x28`, `0x2D`, `0x2E`,
  `0x5B-0x5D`, `0x2C`, `0x6F`, `0x90`, `0xA3`, `0xA5`, `0xA6-0xB3`.
- Media virtual keys: play/pause `0xB3`, next `0xB0`, previous `0xB1`, stop `0xB2`, volume up `0xAF`,
  volume down `0xAE`, mute `0xAD`.
- The `INPUT` struct is 40 bytes on x64; the union must include `MOUSEINPUT` to get that size.

## Updater

Disabled until a minisign key pair exists. `tauri.conf.json` holds a placeholder public key; the
private key must never be committed (store it as the `TAURI_SIGNING_PRIVATE_KEY` repository secret).
