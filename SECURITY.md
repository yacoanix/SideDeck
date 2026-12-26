# Security policy

## Supported versions

Only the latest release receives security fixes. While SideDeck is below 1.0, betas count as releases. Older versions get no fixes; please update first.

## Reporting a vulnerability

Report privately through GitHub: open the [Security tab](https://github.com/yacoanix/SideDeck/security), choose **Advisories**, then **Report a vulnerability**.

Do not open public issues, pull requests or discussions for security problems.

Please include:

- SideDeck version and operating system (PC and Android).
- Steps to reproduce.
- The impact you expect (what an attacker could do).

## What to expect

SideDeck is maintained on a best-effort basis. You will get an acknowledgement as soon as possible, and fixes ship in the next release. There is no bounty program. If you want credit, say so and you will be named in the advisory.

## Threat model

SideDeck lets a second device trigger actions on your PC, so the design assumes the device, the
network and other local programs may be hostile.

- **The device can only press predefined buttons.** It sends "press button `<id>`" and nothing else.
  Commands, paths and arguments are defined only in the PC's local config and are never accepted
  from the device.
- **Localhost by default.** The server binds to `127.0.0.1`. USB uses `adb reverse`, so nothing is
  exposed to the network. Wi-Fi is an explicit opt-in.
- **A token is always required**, even over USB, so other local programs or web pages cannot talk
  to the server.
- **USB and Wi-Fi both use TLS with certificate pinning** and a pairing code to establish trust; there
  is no plain-text mode. Over USB this matters because, with the cable unplugged, another app on the
  tablet could listen on the loopback port: the tablet loads nothing that does not present the pinned
  certificate, and the device token is kept in the app's Keystore-sealed storage and handed only to
  the pinned origin (never kept in web storage).
- **The tablet authenticates the PC before it sends the pairing code.** The editor shows the code with a
  4-character tag derived from the code and the certificate fingerprint (20 bits of an HMAC). The tablet
  checks the tag against the certificate it sees and sends nothing on a mismatch, so a hostile app or an
  impostor on the network never receives a usable code. The tag is short: an impostor needs a certificate whose
  tag matches by luck (about 1 in a million per attempt; a mismatch is detected locally on the tablet, so retries leak nothing), and the
  code is single use, valid for 120 s and locked after 5 wrong tries. See `docs/architecture.md`.
- **The pairing QR carries the code and the whole certificate fingerprint**, so the tablet pins the PC
  before it connects, over USB and Wi-Fi alike: the code is sent once, only to a server presenting that
  certificate, and a channel where it was not seen is not stored. The QR lives as long as the code (120 s,
  single use). Treat it like the code: anyone who can see the screen and reach your network could use it
  first. Do not scan a QR you did not generate yourself.
- **`Origin` and `Host` are checked** on every request and WebSocket upgrade (DNS rebinding and
  cross-site WebSocket hijacking protection).
- **The app has no administrator rights.** Sensors come from NVML and Windows counters, and
  optionally from the LibreHardwareMonitor web server (127.0.0.1 only) and Afterburner
  shared memory, read-only. The one exception is the sensor service (LocalSystem, set up by the
  installer): CPU readings through PawnIO's signed kernel driver and frame rates through a passive
  ETW session. It accepts no input and only writes numbers to a local pipe.
- **What runs elevated** is the installer and uninstaller, the service, the official PawnIO setup
  and, for an update, the downloaded SideDeck installer. PawnIO is pinned by version and SHA-256,
  checked for its publisher's signature and run only from a folder under Program Files. The app can
  ask Windows to elevate only those two, with fixed arguments. See `docs/architecture.md`.
- **Updates** are started by the user, never silently. The installer must be newer and carry a
  minisign signature of the project's key, and it is locked against changes from that check until it
  runs. Limits: it runs from the user's temporary folder, where another program of the same user can
  add files (as with any downloaded installer), and a program that can already control SideDeck's own
  process is outside what the app can defend against.
- **Imported backups are untrusted.** They are size capped, validated like a save, and applied only
  after a preview that lists everything their buttons would do on the PC. A backup file is not
  encrypted: it holds the texts, commands and file paths of your buttons.
- **Minimal Tauri surface:** strict CSP, core-only capabilities, no shell plugin.

## Scope notes

- The in-app updater is off in development builds and in builds without the project's public key.
- Windows installers are not Authenticode-signed. SmartScreen warnings are known and are not a vulnerability by themselves.
- Anyone with write access to your local SideDeck config can define buttons that run programs; protecting that file is the user's responsibility.
