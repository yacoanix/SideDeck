# SideDeck architecture

## Components

- **PC app** (`src-tauri/`, Rust + Tauri 2): system tray, editor window, local HTTP/WebSocket server,
  sensor readers and action executor. Windows only.
- **Editor UI** (`src/`, Svelte 5 + TypeScript): edit pages, buttons, sensor layout and settings.
- **Panel** (`panel/`, plain HTML/CSS/JS): the screen shown on the tablet; served by the PC app.
  Must stay light (target: 2021 Cortex-A53 tablet, 3 GB RAM).
- **Android app** (`android/`, Kotlin, no dependencies): thin fullscreen WebView locked to
  the pinned `https://localhost:<port>/` (USB via `adb reverse`) or the pinned `https://<pc>:<lanPort>/` (Wi-Fi); see `android/README.md`. The panel calls
  `window.SideDeck.setScreenOn(bool)`, `setKeepAwake(bool)`, `setBrightness(percent)` and `setPcLocked(bool)` (when present), see
  _Burn-in protection and screen brightness_. In the other direction the app calls
  `window.SideDeckPanel.setPowerSaving(bool)` when the charger cannot keep up (see `android/README.md`).

## Connection

- **USB:** `adb reverse` maps a device port to the PC server, which stays bound to localhost and speaks TLS with
  the same certificate as Wi-Fi, which the tablet pins (another app on the tablet could otherwise listen on the
  loopback port when the cable is out).
- **Wi-Fi:** pairing code, then TLS with certificate pinning (see _Wi-Fi mode_ below).
- A token is required in both cases. `Origin` and `Host` are validated.

## HTTP and WebSocket protocol

The server listens on `127.0.0.1:<port>` only (default 47130). Every request needs a `Host` of
`localhost:<port>` or `127.0.0.1:<port>`; when an `Origin` header is present it must be
`https://localhost:<port>` or `https://127.0.0.1:<port>` (the loopback listener is TLS only). Anything else gets `403`.

- `GET /` and the other panel files: the embedded `panel/` with `Content-Security-Policy`,
  `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and `X-Frame-Options: DENY`.
- `POST /api/pair`: `{"code":"123456","deviceName":"Tablet"}` returns
  `{"token":"...","deviceId":"...","certProof":"..."}` (body limit 4 KB). `401` for a wrong or expired code,
  `429` plus `Retry-After` during the lockout (5 failures lock pairing for 30 s and invalidate the code).
  Only the SHA-256 of the token is stored (`%APPDATA%\SideDeck\devices.json`).
- `GET /ws`: the first message must be `{"type":"hello","token":"..."}` within 5 s (the token is never
  in the URL). Failure closes the socket with code 1008. At most 8 concurrent clients.

JSON messages over the WebSocket:

| Direction | Message                                                                             |
| --------- | ----------------------------------------------------------------------------------- |
| dev -> PC | `{"type":"hello","token":"<token>"}` first message, authenticates                   |
| PC -> dev | `{"type":"layout","theme":"dark","pages":[...]}` after hello and on every save      |
| PC -> dev | `{"type":"sensors","data":{...}}` snapshot, once per second                         |
| PC -> dev | `{"type":"image","id":"<64 hex>","data":"<base64 PNG>"}` see _Button images_        |
| dev -> PC | `{"type":"press","id":"<button-id>"}` the only action request                       |
| PC -> dev | `{"type":"ack","id":"<button-id>","ok":true}`; on failure `"ok":false,"code":"..."` |
| PC -> dev | `{"type":"power","screen":"on"\|"off"}` off while the Windows session is locked     |
| PC -> dev | `{"type":"state","micMuted":true}` only when the config has a `micMute` button      |
| PC -> dev | `{"type":"autoPage","id":"<page-id>"}` or `"id":null`, see _Automatic pages_        |

A `hello` may add `"only":"power"` (the Android app waiting with its screen off, see _Waking the tablet over
Wi-Fi_). Such a connection gets the `power` message, at once and on every change, and a WebSocket ping every 25 s,
and nothing else; whatever it sends is discarded, so it cannot press. It is closed like any other when the device
is revoked or the listener stops, and after 90 s without a word (not even a pong). It takes one of the 8 client
slots. A PC that predates it ignores the field and sends everything; the app reads only `power`.

`theme` is `"dark"` (neutral dark, amber accent; default), `"sport"`, `"classic"` (dimmed, for the
night), `"classicDay"`, `"aviation"`, `"hifi"`, `"racing"`, `"scope"` or `"crt"`, from `config.json`; any other value,
including the retired `"terminal"`, reads as `"dark"`. The panel draws the look itself (`themes.css`,
`faces.js`). A page is `{"id","name","columns","rows","buttons":[{"id","label","icon?","image?","color?"}]}`
(`columns`/`rows` 1-12, `color` is `#rgb` or `#rrggbb`, button ids and page ids are unique across the whole
tree, folders included). The layout sent to the device is a _view_: it never contains launch targets,
arguments or key combos, only `action` entries of kind `folder` (with its pages), `openPage` and `micMute`.

A page may also carry `indicators`: display-only sensor widgets
`{"id","style","x","y","w","h","sensor","label","unit","min","max","warnFrom?","redFrom?","color?","orientation?","load?","secondary?","subtitle?"}`
placed on the same grid as the buttons (buttons then carry `x,y,w,h` too; without them they flow by
index, one cell each). `sensor` is one of a fixed list (`src-tauri/src/sensors/catalog.rs`). An
indicator has no action, command, path or argument, and the press path only ever looks at buttons.
Elements may not overlap or leave the grid; at most 64 per page. `schemaVersion` 0 files get the default
"Sensors" page inserted first, once, when loaded.

`ack` codes on failure: `unknown` (id not in the config, nothing executed), `invalid`, `failed`,
`timeout` (action or macro step took over 5 s) and `busy` (more than one press per 150 ms on a
connection, or that macro is already running). The
device never receives OS error text.

The device never sends commands, paths or arguments; unknown ids are rejected.

## Automatic pages

A top-level page may carry `autoShow: {"programs": ["obs64.exe"], "games": true}` in `config.json`: up to
10 executable file names (no folders; matched ignoring case) and/or any detected game. It is omitted when
empty and never part of the layout the device gets. `autoPages` (default `true`) switches the whole feature.

- **Detection.** The 1 Hz sensor sampler already asks which process is in front and whether it is a game; it
  reads the name from a process list snapshot (no process is opened) and the window's class. SideDeck's own
  windows, the desktop, the taskbar and its flyouts, alt-tab and task view, and the shell overlays (Start,
  search, notifications, quick settings, touch keyboard, lock screen, permission prompt) are not a change:
  the panel stays as it is while the last program still runs. Once it has exited (its process id no longer
  belongs to that executable; checked in the process snapshot only while such a window, or none, is in
  front) there is nothing in front, after the same two ticks, and the id becomes `null`. Explorer folder
  windows count. Store apps hosted by Windows are seen as `ApplicationFrameHost.exe`.
- **Matching.** A new program counts after it stayed in front for two ticks. A page naming it wins over a
  `games` page; among equals the first page wins (`src-tauri/src/autopage.rs`).
- **Delivery.** `autoPage` carries only the id of a page of the layout, or `null`: once after the layout on
  every connection, then on each change. The device cannot send it.
- **Panel.** It shows the page and, on `null`, returns to where it was (open folders included). A page change
  by hand (swipe, bar, folder, page link) wins: the panel does not move again until the id changes, and does
  not go back afterwards. Nothing moves while a finger is on the screen; a change that arrived during a
  gesture is applied after it, unless that gesture ends in a page change by hand, which wins over it.

## Button images

A button may have an `image`: the id of a picture stored on the PC, drawn instead of the text `icon`
(which stays as the fallback while the picture loads or when it is missing).

- **Store and id.** `%APPDATA%\SideDeck\images\<id>.png`, where the id is the SHA-256 of the stored bytes,
  exactly 64 lowercase hex characters, so it can never be a path. An invalid `image` value in `config.json`
  is dropped (the button stays). A file that no longer matches its id is ignored.
- **Sources.** A file picked in a native dialog (PNG, JPEG, WebP, GIF or SVG, told apart by content), the
  icon of a local `.exe` (full drive-letter path) or a bundled Tabler icon (MIT). All are re-encoded as PNG,
  at most 192x192, keeping aspect ratio and transparency; original bytes are never stored or served. An
  animation keeps its first frame.
- **Input limits.** 10 MB per file, 8192 px per side, 24 million pixels, 128 MB of decoder memory, 1 MB per
  SVG; a stored PNG is at most 256 KiB.
- **SVG.** No file, URL or embedded image is read and no font is loaded (text is not drawn). Entity
  definitions, patterns, filters, compressed SVG and nesting deeper than 64 are refused.
- **Delivery.** Only after authentication, over the WebSocket: after the layout, one `image` message per id
  the layout refers to, sent once per connection. Ids the layout stops referring to are forgotten on both
  sides (and sent again if they come back). At most 256 distinct images; further buttons keep their text
  icon. The device cannot ask for an image. The panel checks the id and the base64 PNG before building a
  `data:` URI.
- **Cleanup.** At startup, files that the config no longer refers to and are older than 24 h are deleted. Never
  after a save: the editor can undo, which may bring a button and its picture back.
- **Unreadable config.** If `config.json` does not parse, the defaults are used and the file is left alone.
  Before a save replaces it, it is copied to `config.corrupt-<unix time>-<n>.json` (the save fails if the
  copy cannot be written). While any such copy exists no image is deleted; remove the copies to resume
  the cleanup.

## Wi-Fi mode (TLS, certificate pinning, discovery)

Off by default (`lanEnabled: false`, editor: Settings > Wi-Fi mode; applied at once, no restart). USB keeps the loopback
listener above (also TLS, same certificate); Wi-Fi adds a **second listener** (`src-tauri/src/lan/`).

- **Where it listens.** On the IPv4 address of every adapter that is up, whose Windows network category is
  **Private** (`INetworkListManager`, joined with `GetAdaptersAddresses` by adapter GUID) and whose address is in
  an RFC 1918 range, on `lanPort` (default 47132). Never `0.0.0.0`, never Public or domain networks, never
  loopback/link-local. The set is re-evaluated every 10 s and on config changes: a network that turns Public
  stops being served and its open connections are dropped. If Windows cannot say, nothing is served.
- **Certificate.** Generated once with rcgen (ECDSA P-256, valid 2024-2074, name `sidedeck.local`) and stored in
  `%APPDATA%\SideDeck\tls\cert.pem` and `key.pem` (never logged, never committed). Devices pin the **fingerprint =
  SHA-256 of the DER certificate**; the editor shows it in groups of four hex digits. An unreadable or mismatched
  pair is replaced (devices then have to pair again). rustls with the `ring` provider; TLS 1.2 and 1.3.
- **Host/Origin.** `Host` must be exactly `<the address the listener is bound to>:<lanPort>` (or
  `sidedeck.local:<lanPort>`); an `Origin`, when present, must be `https://` plus one of those. Anything else is
  `403`, loopback names included. Same token, same `hello` and press-only protocol as USB. The panel's CSP allows
  `wss://<ip>:<port>` (the loopback listener's: `wss://localhost:<port>` and `wss://127.0.0.1:<port>`).
- **Connection limits.** TLS handshake 5 s, request headers 10 s, 32 connections per listener (shared 8 WebSocket
  clients with USB).
- **The pairing tag authenticates the PC before the code is sent.** The editor shows the code with a 4-character tag,
  e.g. `123456-K7QF`. `tag = first 20 bits of HMAC-SHA256(key = code, msg = "sidedeck-pair-tag-v1" || the 32
certificate fingerprint bytes)`, as four Crockford base32 characters (`security::pair_tag`, regenerated with every
  code). The tablet connects first without sending anything, reads the certificate fingerprint, recomputes the tag
  from the code and tag the user typed and compares them in constant time. On a mismatch it **does not send the
  code** and warns the user; only on a match does it send the code, over a connection whose trust manager accepts
  exactly that certificate (no second, unpinned connection), and then pins it. Test vectors
  (`security::tests::pair_tag_known_vectors`, identical in the Android `PairTagTest`): fingerprint bytes
  `00 01 02 ... 1f` with code `123456` gives `PWN5`, `123457` gives `KJEB`, `000000` gives `RCYG`; code
  `123456` with 32 zero bytes gives `HY6C`. The Android field accepts the tag with or without the dash, in any
  case and with spaces (Crockford aliases I/L = 1, O = 0).
  _Strength, honestly:_ the tag is 20 bits. An impostor never learns the code (it is not sent to it), so it cannot
  compute the tag for its own certificate and can only hope to present a certificate whose tag happens to equal
  the typed one: about one chance in a million (2^-20) per attempt. A mismatch is detected locally on the tablet, so the
  user may retry with the same code and nothing leaks. The code itself is single use, expires after 120 s and is locked out after 5 failures, so the
  captured-code attack (a hostile tablet app on the loopback port, or an impostor on the LAN, harvesting the code to
  redeem it on the real PC) no longer works. Over TLS the response also carries `certProof =
base64url(HMAC-SHA256(key = code, msg = fingerprint))` (vector in `cert_proof_known_vector`), which the tablet
  still verifies, but it proves nothing against an impostor by itself (an impostor that received the code could
  compute it): the tag is the authentication. After pairing, pinning makes a man in the middle impossible.
- **QR pairing (USB and Wi-Fi).** Every new code comes with a QR (`security::qr`; drawn as SVG from a module matrix,
  the payload text never reaches the editor and is never logged or stored), whether or not Wi-Fi mode is on. One scan
  pairs every channel that works at that moment: both listeners use the same certificate, one device list and one
  single-use code, so the one token issued is valid on both. Payload (version 2), at most 512 bytes, error correction M:

  `SDPAIR|2|<6-digit code>|<port>|<lanPort>|<64 hex: certificate SHA-256>|<ip>[,<ip>...]|<PC name>`

  `port` is the loopback panel port (USB). The address field holds up to four of the addresses being served and is
  empty while Wi-Fi mode serves nothing; the name is at most 32 characters without `|`. It is neither a URL nor has a
  URI scheme, and the app declares no intent filter for it, so no other app can register to receive it: only the app's
  own "Scan QR" (on the USB and the Wi-Fi setup screens) reads it. The tablet treats it as untrusted input: strict
  parsing, canonical RFC 1918 addresses only (no host names, public, loopback or link-local addresses; the loopback
  host is a constant of the app, never read from the QR), ports 1024-65535; a higher version number answers "update
  the app", any other one "not valid".

  The tablet first asks loopback and then each address for its certificate (2 s each, nothing sent), then sends the
  code **once**, to a channel that presented the certificate in the QR: the one of the screen the user started from if
  it matched, else the other. The request is made with the trust manager pinned to that certificate, with the usual
  `certProof` check, so no other server ever receives the code, on USB either (with the cable out, another app on the
  tablet could listen on the loopback port). The token is then stored for USB if loopback matched and for Wi-Fi, with
  the address that matched, if one did; a channel whose certificate was not seen to match is never written. The mode
  becomes that of the channel the request used, and the panel port is changed only when loopback matched on the QR's
  port. Everything is written at once, and nothing is written if the Keystore cannot seal every token. If the scan
  would replace an existing USB or Wi-Fi pairing, one dialog names what and asks first, before anything is sent.

  Because the whole 256-bit fingerprint arrives over the camera, from the screen the user is looking at, there is
  nothing to compare by eye and the 4-character tag is not needed: it exists only to carry a few bits of the
  fingerprint through a human. The code inside the QR is the same one, with the same limits (120 s, single use,
  lockout); the editor removes the QR when the countdown ends.
  _What it does not protect against:_ anyone who can see the screen can photograph the QR (or read the digits) and,
  if they are on the same Private network, race the user to redeem it; the user's own pairing then fails as
  "expired or used", and the unknown entry in the Devices tab must be removed. A QR made by someone else leads the
  tablet to their PC: they get the presses and choose what the panel shows, nothing on the user's PC. Shared test
  vectors: `src-tauri/src/testdata/qr-pairing-v2.json`.

- **Discovery (UDP 47131, only with Wi-Fi mode and `discovery: true`).** The socket is bound to the interface
  address only, never to `0.0.0.0` (Windows delivers subnet and limited broadcasts to a socket bound to a unicast
  address too; binding to the directed-broadcast address is refused). A datagram of at most 128 bytes that is
  exactly `{"type":"discover","v":1}` from a peer on the same subnet gets a unicast reply
  `{"type":"sidedeck","name":"<PC name>","port":<lanPort>,"fp":"<64 hex>"}`. Everything else is ignored silently;
  replies are limited to 20 per second per socket and never contain a token or a code.
- **Firewall.** The app itself never touches the firewall (no admin rights). The NSIS installer
  (`src-tauri/windows/hooks.nsh`, always elevated) does, with two inbound allow rules,
  both bound to the installed `sidedeck.exe`, `profile=private`, `remoteip=localsubnet`:
  - `SideDeck Wi-Fi panel (TCP)`: local ports `1024-65535`. `lanPort` is a per-user setting that can change after
    installation, so a single port would break it; the server rejects ports below 1024, and the program, profile
    and subnet conditions are what restrict the rule.
  - `SideDeck Wi-Fi discovery (UDP)`: local port `47131`.

  They are deleted by these exact names before being added (no duplicates on reinstall or upgrade).
  Uninstalling removes the ones that allow its own program, after removing the files, except when the uninstaller
  runs as part of an update. The loopback port needs no rule. A netsh
  failure is logged in the installer details and does not abort.
  Without the rules (a build run from source) Windows asks when Wi-Fi mode first listens: allow
  Private networks only. A block rule that Windows created from an earlier "Cancel" wins over ours and must be
  removed by the user (Windows Defender Firewall > inbound rules); the installer never touches rules it did not
  create. If the port is blocked, the listener works but the tablet cannot reach it; the editor shows what is
  listening and the hint.

- **Config.** `lanEnabled` (false), `lanPort` (47132, not equal to `port` or 47131), `discovery` (true). The
  editor changes the first and the last through `set_lan(enabled, discovery)`; `save_config` keeps them.

### Android side

Settings > Connection: **USB** (default) or **Wi-Fi**, plus "fall back to Wi-Fi when USB is unreachable"
(default on, needs a Wi-Fi pairing). Wi-Fi setup: _Search PC_ (UDP broadcast, results show name and the first
groups of the fingerprint) or manual `IP:port`, then the native pairing screen: it connects once to read the
server's fingerprint (provisional trust, nothing sent yet), shows it for comparison with the editor; the user types
the code with its tag, the tablet checks the tag against that fingerprint and only then sends the code with a trust
manager that accepts exactly that certificate. The `certProof` is verified as an extra check before the pairing is stored in the app-private preferences (`MODE_PRIVATE`; `allowBackup` is off and the data
extraction rules exclude it) with the token sealed by an Android Keystore key (AES-GCM, platform API, no AndroidX).
_Scan QR_, on this screen and on the USB pairing one, needs the CAMERA permission, asked only when tapped; the camera is optional
(`uses-feature required="false"`) and refusing it, or having none, leaves the code flow. Decoding uses ZXing core
(Apache-2.0) on the platform camera API, without Google Play Services; frames are only held in memory and the
camera is released on pause, on success and on leaving.
USB pairing is the same screen aimed at `127.0.0.1:<port>` (through `adb reverse`) and stores only
`{fingerprint, token}`. The WebView proceeds past its certificate error (`onReceivedSslError`) only when the
certificate's SHA-256 equals the pinned fingerprint and the URL is the paired origin; with no pairing it loads
nothing. `network_security_config` allows no cleartext traffic. Navigation, subresources and the JavaScript bridge
are locked to the paired origin. The token reaches the panel through the bridge getter `SideDeck.getToken()`, which
answers only on that origin (checked on every call); DOM storage is off, so there is no copy of the token in the
WebView, and a re-pairing simply replaces the native one. When the PC revokes the device the panel calls
`SideDeck.tokenRejected()`, the app forgets the token and returns to the native pairing screen.

### Sensor snapshot

```json
{
  "gpu": {
    "name": "...",
    "temp": 45,
    "load": 1,
    "coreClock": 210,
    "memClock": 405,
    "power": 38.5,
    "vramUsed": 2579,
    "vramTotal": 10240,
    "fanPct": 53,
    "fanRpm": 1001,
    "limits": { "power": false, "temp": false, "voltage": false, "noLoad": true }
  },
  "cpu": {
    "name": "...",
    "temp": 59.6,
    "load": 5.4,
    "clock": 4300,
    "power": 49,
    "cores": [{ "load": 13.6, "temp": 59.6, "clock": 3600 }]
  },
  "ram": { "usedMb": 20667, "totalMb": 32768 },
  "fps": { "value": 143.9, "avg": 131.2, "low": 92.4, "app": "game.exe" },
  "sources": {
    "native": true,
    "lhm": false,
    "afterburner": true,
    "cpuService": "ok",
    "fpsService": "ok",
    "gpuExperimental": false
  }
}
```

Every missing value is `null` (no data, no source provides it). `power` is only taken from a source
whose unit is watts. `vramTotal` is the `maxLimit` of the `Memory usage` source.

## Button actions

A button in `config.json` may have an `action`, a tagged object (`"kind"`); no action is a no-op that
still acks `ok`. Everything is defined on the PC; the device only sends the button id.

| kind          | fields                                                               | notes                                                                                                                                     |
| ------------- | -------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `launch`      | `target`, `args?` (list), `cwd?`                                     | `ShellExecuteExW` "open", no shell. `http`/`https` URLs, paths, programs; other schemes are refused; URLs take no args                    |
| `keys`        | `combo`: `["ctrl","shift","esc"]`                                    | `SendInput`, 1-6 keys, pressed in order, released in reverse                                                                              |
| `media`       | `key`: `playPause\|next\|previous\|stop\|volumeUp\|volumeDown\|mute` | media virtual keys via `SendInput`                                                                                                        |
| `micMute`     | `mode`: `toggle\|mute\|unmute`                                       | Core Audio `IAudioEndpointVolume` of the default capture devices (communications and console) on a dedicated COM thread                   |
| `volume`      | `level`: 0-100                                                       | volume of the default output device; a level above 0 also unmutes it, 0 leaves mute as it was                                             |
| `audioOutput` | `devices`: 1-8 `{id, name}`                                          | makes a device the default output, or cycles through several (see Sound)                                                                  |
| `folder`      | `pages`: list of pages                                               | opens nested pages on the panel (first page), max depth 3                                                                                 |
| `openPage`    | `pageId`                                                             | jumps to a top-level or folder page by id                                                                                                 |
| `text`        | `text`                                                               | typed in step with the app (see below), 1-1000 characters; newline is Enter, tab is Tab, no other controls                                |
| `system`      | `command`: `lock\|sleep\|displayOff\|restart\|shutdown`              | Win32 calls, no shell, no admin; applications are never forced to close                                                                   |
| `macro`       | `steps`: 1-20 steps                                                  | `keys`, `text`, `media`, `micMute`, `volume`, `audioOutput`, `launch` or `delay` (`ms` 10-10000, 30 s in total); no nesting or navigation |

Key names (case-insensitive): letters, digits, `f1`-`f24`, `ctrl|shift|alt|win` (plus `l`/`r` variants),
`esc tab enter space backspace capslock numlock scrolllock printscreen pause insert delete home end pageup pagedown
left up right down menu`, `num0`-`num9 nummultiply numadd numsubtract numdecimal numdivide`, punctuation (`minus equals comma period
slash backslash semicolon quote backtick lbracket rbracket` or the character) and `volumeup volumedown volumemute
medianext mediaprevious mediastop mediaplaypause`. An unknown name, a non-http(s) URL, a bad enum value, a missing
`openPage` target or an empty folder makes that button invalid: it is dropped at load and logged once (button id
only, never targets or arguments). Duplicate button or page ids are dropped as well.

**Sound.** Both kinds run Core Audio on a dedicated COM thread with a 3 s limit (`actions/win/audio.rs`). The
volume is that of the default output of the console role. `audioOutput` makes a device the default for the
console, multimedia and communications roles. With one device it switches to it; with more it takes the next one
in the list after the current console default, skipping those not active (or the first active one when the
current default is not listed). It answers `failed` when none of them is active. A device is stored as its
Windows endpoint id, which only means something on that PC, plus its name to show it in the editor while it is
not connected: after importing a backup on another PC the button fails until its devices are chosen again.

Windows has **no documented API** to change the default device. SideDeck uses the undocumented COM interface
`IPolicyConfig`, as SoundSwitch and EarTrumpet do, declared by hand in `actions/win/policy.rs`. A Windows update
may change or break it; if it is not available the button answers `failed`. No admin rights are needed.

**Macros** run in order on their own task and stop at the first failing step, whose code is the `ack`. The `ack`
arrives when the macro ends; meanwhile the connection keeps getting sensors and serving presses. The 5 s limit
applies to each step (a `text` step also gets its typing time), not to the delays or the whole
macro. One button's macro never runs twice at once (`busy`,
across all devices). A started macro finishes even if the device disconnects, is revoked or Wi-Fi mode stops;
quitting SideDeck drops it at its next pause. Each step releases the keys it presses in the same `SendInput`
call, so no key stays held down between steps.

**Typing.** Unicode input is read late: an app looks a typed character up when it takes the key from its queue,
so keys that pile up while it is stalled (Windows 11 Notepad drawing emoji) all turn into the newest one. A text is
therefore sent one UTF-16 code unit per `SendInput` call (the halves of a surrogate pair too), and after each one
SideDeck pauses 10 ms and makes three `SendMessageTimeoutW(WM_NULL)` round trips to the window with the keyboard
focus: sent messages are served before input, so a stalled app answers only when it pumps again and the later round
trips once it has taken the key. Windows offers no way to see another thread's queue, so this is strong but not
a guarantee. A window that does not answer within 1 s, or refuses the message (a program running as
administrator, which would drop the keys anyway), stops the text with `failed`; a whole text that exceeds its
budget (3 s plus 60 ms per code unit) stops with `timeout`.

A `text` button runs on its own task like a macro: its `ack` arrives when it ends, the 5 s limit grows with the
length, and it goes on if the device disconnects. While a text is being typed, from a button or a macro step, every
other keyboard action (`keys`, `media`, `text`) from any device is refused with `busy` and not queued; a macro
that meets this stops at that step. Typing goes to the window in front when it starts: if another window, or none,
is in front before any code unit, it stops with `failed`, also when an Enter or Tab of the text itself caused the
change (between the halves of a surrogate pair, a moment without a window is waited out). The one exception is the
Start menu, which hands the foreground to search when typing starts (so `win`, delay, text, `enter` works): if the
text started in `StartMenuExperienceHost.exe`, the foreground may move once to `SearchHost.exe`, with up to 500 ms
without a window (nothing is typed meanwhile). Both are told by their full path under the Windows folder's
`SystemApps`; a process that cannot be read gets no exception.

**System commands.** `lock` is `LockWorkStation`; `sleep` is `SetSuspendState` (sent 300 ms late so the `ack` gets
out first); `displayOff` posts `SC_MONITORPOWER` without waiting for any window; `restart` and `shutdown` are
`ExitWindowsEx` without the force flags, after enabling `SeShutdownPrivilege` on SideDeck's own token.

**Confirmation.** `"confirm": true` on a button (omitted when false) makes the panel arm it on the first tap and
send the press on a second one within 3 s (one sooner than 500 ms is taken for an accidental double tap and
ignored, without extending the 3 s); swiping or changing page disarms it. When an automatic page switch disarms
a button, taps on buttons are also ignored for 1 s, so the second tap cannot press what moved under the finger. `restart` and `shutdown` always
confirm. The layout carries only that flag: texts, steps, targets and commands never reach the device. The
confirmation is a panel feature against accidental taps, not a security check on the PC.

**Folders** are nested pages stored inside the `folder` button. The panel builds the folder page on demand, adds a
`Back` header button automatically and navigates locally; the server only validates ids (nested ones are found by
`Config::find_button`) and a press on a folder/`openPage` button executes nothing.

The OS layer sits behind the `Executor` trait (`actions/mod.rs`), so press handling is tested with a fake.

## Backup, import and duplicate

A backup (`backup/`) is one JSON file holding the pages (with their buttons, indicators and page
rules), the theme, the animation, the automatic page switch and the images the buttons use. Tokens,
devices, keys, ports and machine settings are not part of the format. It is **not encrypted**: it
contains the texts, commands and paths of the buttons. File paths come only from native dialogs on the
PC, only the editor window may call these commands, and the device has no part in any of it.

An imported file is untrusted. It is limited to 64 MiB and 512 images, every image is decoded and
re-encoded, ids that look like paths are refused and the pages pass the same strict validation as a
save. Nothing is applied until the user confirms a preview of exactly the content held in memory,
which lists **everything a button would do on the PC**, folders included: program, arguments and
working folder; the whole typed text; key combinations; system commands; media and microphone keys; volume levels and output device names;
and every macro step, delays included. Hidden and reordering characters are spelt out (`\u{202e}`),
line breaks in typed text are marked, and nothing is shortened. It also warns that typed text and key
presses can run programs on their own. The preview matches on every action and step kind, so a new
one does not compile until it is described.

Applying first writes the current state to `backups\auto-*.json` in the data folder (the last five
are kept) and replaces only the content listed above. "Undo import" restores it while that content
has not changed since.

The editor can also **duplicate** a button or a page. The copy keeps every field (confirmation and
macro steps included) with new ids, links between the copied pages follow the copy, and a page's
automatic-show rule is not copied.

## Opening the panel on a USB device

The adb monitor (`adb.rs`) lists devices every 3 s and applies `adb reverse`. With `adbAutoOpen` on, it then asks
the device whether it has the app (`pm path io.github.yacoanix.sidedeck`, read only as yes or no) and, if it does,
runs three fixed commands on it: `input keyevent KEYCODE_WAKEUP` (wakes, never toggles), `wm dismiss-keyguard` and
`am start` of the app. A swipe lock goes away; with a PIN, pattern or password Android only shows its prompt,
nothing is typed or bypassed, and SideDeck is there after the user unlocks.

- A device without the app is left alone. If the check gets no answer (timeout, adb error, still booting) it is
  tried again every 10 s, five times at most.
- It needs at least one paired device. The PC cannot tell which paired device an adb serial belongs to, so any
  USB device with the app and debugging authorized is woken.
- While the Windows session is locked it waits, and runs after the unlock if the device is still connected.
- Once per connection (and after an unlock, below), whether the three commands work or not. A serial listed as
  `offline` or `unauthorized`, or missing for less than 15 s (adb server restart, USB re-enumeration), is still the
  same connection.
- The monitor also runs when SideDeck starts in the tray, and keeps polling until adb and the device are ready.

### After the PC is unlocked

While the PC is locked the panel stops keeping the screen on, so Android goes to sleep behind its lock screen.
The monitor follows the lock state and, on unlock, runs the same steps again on the devices that were in use as
a panel when the lock began. Each question is answered with two read only commands, `dumpsys power`
(`mWakefulness`) and `dumpsys window` (`mCurrentFocus`, and `showing=` of `KeyguardServiceDelegate`), whose
output only decides yes or no.

- **As the lock begins**: the device counts as a panel when SideDeck is its top app (`mFocusedApp` of
  `dumpsys window`), which stays true behind the lock screen and with the screen off. So a tablet that was already
  off, by hand or by its timeout, is woken after the unlock, and one with another app (or the launcher) on top is
  not. A device that does not name its top app counts unless it clearly is not awake, shows its lock screen or has
  another window focused.
- **At the unlock**: a device that is awake with no lock screen is left alone (the panel comes back by itself
  there), and so is one with another app on top.
- No answer counts as "was a panel" and "needs opening", so a slow device is still brought back.
- A lock, unlock and lock in quick succession keeps the reopening pending, and the lock is checked before each
  of the three commands, so none is sent once the PC is locked again. One device never has two openings at once.
- Over Wi-Fi the PC cannot wake anything: the app does it itself, see below. With both a cable and Wi-Fi mode, both
  may act; the second finds the panel already there.

### Waking the tablet over Wi-Fi

Only the app can turn its screen on without a cable. `PanelWakeService` (a foreground service of type
`connectedDevice`) runs only when the screen went off (power key or timeout) with the panel of a Wi-Fi paired PC in
front, and the switch _Wake up when the PC is unlocked_ (on by default) is on. Meanwhile the page drops its own
connection (`window.SideDeckPanel.suspend()`/`resume()`, keeping what it shows) and the service opens a
`"only":"power"` one with the same pinned certificate, token, `Host` and `Origin` as the panel.

- **When it wakes.** On a change from locked to unlocked, once. What the panel last heard (`setPcLocked`) counts, and
  a lock seen before the connection dropped still counts after reconnecting; a first or repeated "unlocked" never
  wakes, and nothing wakes while the PC is locked.
- **How.** A short `SCREEN_BRIGHT_WAKE_LOCK | ACQUIRE_CAUSES_WAKEUP`, plus, over a swipe lock only, the activity
  (still on top under the lock screen) sets `turnScreenOn` and `showWhenLocked`, asks Android to remove the lock and
  clears both again. With a PIN, pattern or password the screen is only lit: the panel is never shown over it. No
  activity is started from the background, and there is no overlay, alarm or full-screen intent.
- **Notifications must be allowed.** Samsung does not let an app without them light the screen with a wake lock, and
  Android lets an activity turn the screen on only once per launch. The app explains this and asks the first time
  the Wi-Fi panel is shown, and the settings screen warns while they are off.
- **When it stops.** The panel is back in front, the user unlocks the tablet, the PC refuses the token, or, on
  battery, after 2 hours (counted again from each time it is unplugged). On the charger it has no limit and holds a
  Wi-Fi lock. It holds a partial wake lock while it runs and reconnects with a backoff of 1 s to 30 s.
- With another app or the home screen in front when the screen goes off, it does not run.

## Who is connected

`presence.rs` keeps one entry per authenticated WebSocket (device id, listener, full or power-only), added after
the `hello` and removed when the connection ends, which also stores `lastSeen` and `lastTransport` in
`devices.json`. Only the editor reads it: the Devices tab shows a device as connected, asleep and waiting for the
PC, or last seen. A peer that vanished without closing stays listed until its socket fails. A device's name is
set once, from the pairing request, and afterwards only by the user on the PC.

## Tray and editor window

SideDeck lives in the system tray (`tray.rs`). The icon is `tray-dark.ico` on a light taskbar and
`tray-light.ico` on a dark one (read from `SystemUsesLightTheme` at startup). Menu: **Open editor**, **New
pairing code**, **Start with Windows** (checkbox) and **Quit**; labels follow the Windows locale (en/es). A left
click on the icon opens the editor. Only one instance runs (`tauri-plugin-single-instance`): a second launch
shows the editor of the running one.

The editor window is created on demand (`tray::open_editor`) and **destroyed** when closed: the Rust process
(server, sensors, adb monitor, tray) keeps running without any WebView2 process, which keeps the idle footprint
to a few MB. `RunEvent::ExitRequested` without an exit code is cancelled; only the tray's Quit exits. The
autostart entry (`tauri-plugin-autostart`, `HKCU\...\Run`, no admin) starts the app with `--minimized`, which
skips opening the window.

Capabilities stay at `core:default` for the `main` window. The dialog and autostart plugins are used from Rust
only (no plugin permissions are granted to the webview), and there is no fs or shell plugin.

## Editor and IPC commands

The editor (`src/`) edits a copy of the config and talks to Rust through typed wrappers in `src/lib/api/`.
Every command validates its input in Rust (`editor.rs` holds the testable logic, `commands.rs` the thin Tauri
wrappers):

| Command                              | What it does                                                                         |
| ------------------------------------ | ------------------------------------------------------------------------------------ |
| `get_config`                         | The config in force.                                                                 |
| `update_status`                      | Whether this build can update and what was found.                                    |
| `check_for_update`                   | Looks for a newer release now.                                                       |
| `dismiss_update`                     | "Later": hides the offer.                                                            |
| `install_update`                     | Downloads, verifies and installs it (see Updater).                                   |
| `save_config(config)`                | Strict validation, atomic write, live push to the panels. Returns the stored config. |
| `list_devices` / `revoke_device(id)` | Paired devices and how each is connected (never the hash) / remove one.              |
| `rename_device(id, name)`            | Renames one on the PC; refused when empty, too long or with invisible characters.    |
| `key_names` / `validate_keys(combo)` | Key names of the executor's table / `{valid, invalid[]}` for a combo.                |
| `set_lan(enabled, discovery)`        | Wi-Fi mode and discovery switches; applied at once, kept by `save_config`.           |
| `get_autostart` / `set_autostart`    | Read or toggle the `HKCU\...\Run` entry (the tray checkbox follows).                 |
| `pick_path(folder)`                  | Native file or folder dialog; returns only the chosen path text.                     |
| `list_audio_outputs`                 | Active output devices (id and name); editor window only.                             |
| `export_backup` / `choose_backup`    | Save a backup / read one and return its preview (see Backup, import and duplicate).  |
| `apply_import(id)` / `cancel_import` | Apply or drop the previewed backup.                                                  |
| `can_undo_import` / `undo_import`    | Whether the last import can be undone / undo it.                                     |
| `get_status`, `new_pairing_code`     | Server/adb/sensor/Wi-Fi status and a fresh pairing code.                             |
| `take_pairing_request`               | The tray asked for a code while the window was closed (read once).                   |
| `close_editor`                       | The closing editor has stored everything: destroy its window.                        |

`save_config` differs from loading: the loader silently drops what cannot work so the app always starts, while a
save **refuses** the whole config and returns an `AppError` that lists every problem (button ids and reasons,
never targets or arguments). The ports, `lanEnabled` and `discovery` are not editable through it (the last two have `set_lan`) and keep their current
values. The file is written to `config.json.tmp` and renamed over `config.json`.

### Live layout push

The live config is a `tokio::sync::watch` channel (`AppState::config_tx`). Each WebSocket client subscribes; when
`save_config` publishes a new config, every connected panel receives a fresh `layout` message (theme and pages)
and the panel redraws without reloading. `adbAutoReverse`/`adbAutoOpen` are read live too, and the sensor sampler follows the `sensors` settings
(LibreHardwareMonitor and Afterburner toggles and the LHM port) through its own `watch` channel, applied on its next tick. Revoking a device
bumps `devices_rev`, so its open connections close immediately with code 1008 (`revoked`).

The editor has no Save button (`src/lib/editor/config-store.svelte.ts`). All writes of the config share one queue,
and each is built when its turn comes. A settings change sends the stored config with only its own fields
replaced. Page edits are saved after each gesture, or after a pause or on leaving a field while typing; what a
button does is applied with "Done", Enter or on leaving its form, and an incomplete button stays in the editor
only. Undo and redo keep snapshots of the pages for the session. On close, the window is hidden, told with the
`editor-closing` event to store what is pending, and destroyed by `close_editor` (or after 3 s). The tray's
Quit and the exit after launching an update do the same before the app exits.

In the editor a page is a grid; a button's position is its index in the page's `buttons` (row by row), so the
editor appends to the first free cell and reorders with the arrows. Folders nest up to three levels.

## Lock detection

Every second the PC runs two probes (no admin, no hidden window): the session lock flag
(`WTSQuerySessionInformationW`, `WTSSessionInfoEx`) and the name of the input desktop (`OpenInputDesktop` +
`GetUserObjectInformationW(UOI_NAME)`). The flag alone decides whenever Windows gives it: it reads locked from the
clock screen, through the password prompt, until the user signs in. Only when it is unknown does the desktop decide
(anything but `Default` counts as locked). So a UAC prompt is not a lock, and **a screen saver that does not lock no
longer blackens the panel**. While locked the `power` message says `off` and the panel goes black and
dims. The first probe runs before anything listens, so starting with the PC locked never looks unlocked.

## Security model (summary)

The device can only ask "press button `<id>`". Everything executed is defined in the PC's local
config. Localhost by default, token always (even over USB), TLS + pinning on both USB and Wi-Fi, `Origin`/`Host`
checks, no admin rights in the app, and one kernel driver
(PawnIO) used only by the separate sensor service below, which also measures frame rates through ETW.
See [SECURITY.md](../SECURITY.md).

## Burn-in protection and screen brightness

Pixel shift is always on, one device pixel every 16 s or less around a square of at least +/-4 px (about 8.5
minutes per cycle, no transition). Labels and frames are dim, only changing values are bright, never pure white.
The screensaver is optional and off by default, and only OLED/AMOLED screens get a warning.

| State                        | Panel                                  | Screen                                       |
| ---------------------------- | -------------------------------------- | -------------------------------------------- |
| Connected                    | Pages                                  | Kept on                                      |
| PC locked                    | Black                                  | Not kept on, backlight dimmed until unlock   |
| No connection, first 10 min  | Permanent "No connection" message      | Kept on, normal brightness                   |
| No connection, later         | Same message                           | The device's timeout decides, never dimmed   |
| Connection lost while locked | Black, as before; a tap shows the text | As locked; after the tap, as "No connection" |

A tap while there is no connection starts the 10 minutes again, and reconnecting ends them. The lock state is sent
before the first layout of every connection, so a panel that reconnects while the PC is locked is not lit by it,
and a connected and unlocked panel is never left dark. The Android app also forgets what a page asked of the
screen whenever a page load starts or its native waiting screen appears.

The panel tells the Android app what it wants through the bridge: `setScreenOn(false)` (let it sleep and dim,
for the lock only), `setScreenOn(true)` and `setKeepAwake(false)` (let it sleep without dimming). An app without
`setKeepAwake` gets `setScreenOn(false)` instead after the 10 minutes, so it dims then.

**Brightness.** By default the device's own brightness applies. The Settings tab can fix a level instead
(`panelBrightness` in `config.json`, 10-100 percent, absent for the device's own). It travels as `brightness` in the
`layout` message, so a save applies at once, and reaches the app through `setBrightness(percent)` (negative: the
device's own). The app honours it only on the pinned page, clamps it to 10-100, applies it as a window brightness
override (no system setting, no permission) and remembers it for its native waiting screen. Dimming while the PC
is locked wins. It is not part of backups, as the right level depends on the device and its room.

## Sensor service (CPU and FPS)

`sidedeck-sensors.exe` (`src-tauri/sensors-service`) is a small Windows service, without Tauri, that
reads CPU temperature and package power through the [PawnIO](https://pawnio.eu) driver and measures
frame rates with Event Tracing for Windows (ETW). It is the one approved exception to "no drivers, no
admin": the app stays unprivileged and never installs or starts it (see [Installation](#installation)). The pipe protocol,
server and client are in `src-tauri/sensors-ipc`.

```
PawnIO.sys <- PawnIOLib.dll <- sidedeck-sensors.exe (LocalSystem) -> named pipe -> SideDeck (user)
                   ETW session ----^
```

### What is read

- AMD family 17h, 19h and 1Ah models that Linux `k10temp` names, and, **experimentally**, the
  client Core models of Linux's RAPL list (`cpu.rs`). Anything else reports "unsupported" and the
  driver is never opened.

**AMD**

- Temperature: Tctl (SMN `0x59800`) minus k10temp's offset for the few models that have one, held
  under `Global\Access_PCI` (100 ms timeout; the sample is skipped when it is not obtained).
- Power: RAPL package energy (MSR `0xC001029B`, unit `0xC0010299`) divided by the time between
  samples. The thread is pinned to one processor, so on a multi-socket board it is one socket.

**Intel (experimental, never run on hardware)**

- Sandy Bridge to Panther Lake client Core models (family 6), with CPUID leaf 6 reporting the digital
  thermal sensor (EAX bit 0) and package thermal management (bit 6). Servers and Atom are left out.
- Temperature: TjMax (`MSR_TEMPERATURE_TARGET` `0x1A2`, bits 23:16) minus the digital readout of
  `IA32_PACKAGE_THERM_STATUS` (`0x1B1`, from bit 16), as Linux `intel_tcc` does. There is no value
  when bit 31 (reading valid) is clear, TjMax is outside 70-125 or the result is not above 0.
- Power: `MSR_PKG_ENERGY_STATUS` (`0x611`) with the unit of `MSR_RAPL_POWER_UNIT` (`0x606`); more
  than 1000 W is discarded.
- These MSRs belong to the package, so the core that reads them does not matter. No
  `Global\Access_PCI`: MSR reads do not go through PCI space.
- The hypervisor bit is not checked: Windows sets it on real machines with Hyper-V or memory
  integrity. Virtual machines normally lack the thermal bits or fail the reads.
- The pipe protocol does not say the vendor: the app asks its own CPU to mark the status as
  experimental.

**Both**

- Modules: the official signed `AMDFamily17.bin` and `IntelMSR.bin` (`sensors-service/module/`);
  only the one of the CPU's vendor is loaded, and only read functions are called (`IntelMSR` also has
  a write function, never used). No other module is shipped.
- 1 Hz, only while a pipe client is connected; otherwise the driver handle is closed.
- On a driver error the handle is closed and the next attempt waits 5 s, doubling up to 5 minutes.

### Privileges

PawnIO's device has the DACL `D:P(A;;GA;;;SY)(A;;GA;;;BA)` (from its INF), so the reader has to be
SYSTEM or an administrator. The service runs as **LocalSystem** with:

- `RequiredPrivileges` = `SeChangeNotifyPrivilege` only (the SCM removes every other privilege). The
  PawnIO driver source performs no privilege check. ETW needs none either: starting, enabling and
  consuming a real-time session is granted by account (LocalSystem, administrators, Performance Log
  Users and the two service accounts; see Microsoft's `StartTrace`, `EnableTraceEx2` and `OpenTrace`
  pages), and `SeSystemProfilePrivilege` is only for kernel profiling, which is not used.
- Service SID type **unrestricted**. A restricted SID gives a write-restricted token, which the
  device's DACL would refuse, because the device is opened for reading and writing.

Rejected: `LocalService` or a virtual account (the device refuses them); loosening the device ACL
(it would open the driver to more processes).

It refuses to install or run unless its own exe, with links resolved, is under Program Files.
`PawnIOLib.dll` is loaded only from the `InstallLocation` of PawnIO's HKLM uninstall entry, only if
that is under Program Files, and only with a valid Authenticode signature from `namazso.eu`
(organization `namazso`). Pinning a file hash was rejected: every PawnIO update would break it.
Revocation is not checked online. Talking to the driver with `DeviceIoControl` directly, without the
DLL, was rejected for now: the DLL is PawnIO's public interface.

### Pipe

`\\.\pipe\SideDeck.Sensors.v1`, outbound only (`PIPE_ACCESS_OUTBOUND`), byte mode, remote clients
rejected, first-instance flag, 4 instances, 256-byte buffer. DACL:

```
D:P(A;;GA;;;SY)(A;;0x120089;;;IU)
```

SYSTEM has full control; interactive users get `FILE_GENERIC_READ`, which does not include
`FILE_CREATE_PIPE_INSTANCE`. The service never reads from a client. Each instance has its own thread
with a 500 ms write timeout, after which the client is disconnected.

Frames are 156 bytes (version 2), little-endian, one per second:

| offset | size | field                                                   |
| ------ | ---- | ------------------------------------------------------- |
| 0      | 4    | magic `SDSN`                                            |
| 4      | 2    | version (2)                                             |
| 6      | 1    | CPU: 0 ok, 1 unsupported CPU, 2 PawnIO missing, 3 error |
| 7      | 1    | flags: bit 0 temperature present, bit 1 power present   |
| 8      | 4    | temperature, degrees Celsius (f32, -55 to 150)          |
| 12     | 4    | package power, watts (f32, 0 to 1500)                   |
| 16     | 8    | Unix time in milliseconds (u64)                         |
| 24     | 1    | FPS: 0 ok, 1 access denied, 2 no free session, 3 error  |
| 25     | 1    | number of FPS entries, 0 to 8                           |
| 26     | 2    | zero                                                    |
| 28     | 128  | 8 entries: pid (u32), FPS, average, 1% low (3 x f32)    |

FPS values are above 0 and at most 10000; an average or 1% low of 0 means "not available"; pids are
not 0 and not repeated; unused entries are zeros.

**Versions.** A version 1 frame is the first 24 bytes, with version 1. The app still accepts it, so an
installed older service keeps providing the CPU readings, and reports "the sensor service needs
updating" for FPS. A version above 2 is reported as "update SideDeck" and the app retries only every
30 s. An app from before version 2 rejects version 2 frames: its status stays at "waiting for data"
(it retries every 5 s) and its other sources keep working. The pipe keeps its `.v1` name.

The app rejects any other size, magic, version, state, flag or out-of-range value and drops the
connection; frames more than 5 s away from the clock are ignored. Before reading it checks that the
pipe's server process id (`GetNamedPipeServerProcessId`) is the pid the service control manager
reports for `SideDeckSensors`, and it opens the pipe with anonymous impersonation level.

### Frame rates

A real-time ETW session (`sensors-service/src/fps/`), with no log file: nothing is injected or hooked,
no game process is opened and no driver is involved. Providers, ids, keywords and levels follow
[PresentMon](https://github.com/GameTechDev/PresentMon) (MIT, `PresentData/ETW/` and
`PresentMonTraceSession.cpp`, commit `02aa098`) and the manifests registered in Windows. Only the listed
ids pass the session's event id filter:

| Provider                           | Event ids                            | Keyword     | Covers                      |
| ---------------------------------- | ------------------------------------ | ----------- | --------------------------- |
| `Microsoft-Windows-DXGI`           | 42/43 Present, 55/56 multiplane      | `0x8..02`   | Direct3D 10, 11, 12         |
| `Microsoft-Windows-D3D9`           | 1/2 Present                          | `0x8..02`   | Direct3D 9                  |
| `Microsoft-Windows-DxgKrnl`        | 184 Present                          | `0x8000001` | Vulkan, OpenGL and the rest |
| `Microsoft-Windows-Kernel-Process` | 2 ProcessStop (only the pid is read) | `0x10`      | Forgetting ended processes  |

The first two are required; without the others there is no Vulkan/OpenGL fallback, or ended
processes just age out. DxgKrnl's Performance keyword is never used (PresentMon warns that it can slow
Windows down).

- **One frame, counted once.** Each process has a stream per API and swap chain (or window), and only
  one stream is reported, never a sum: the busiest DXGI/D3D9 one, or the kernel's when there is none or
  when it shows more than twice as many frames (a Vulkan game with a small DXGI overlay).
- Test presents (`DXGI_PRESENT_TEST`) are ignored, and a "do not wait" present counts only if it
  succeeds. `dwm.exe` (found by name in a process list snapshot) is never reported.
- **FPS:** frames divided by their total time over about the last second of the stream. A process
  disappears 2.5 s after its last present (ETW delivers up to a second late).
- **Average:** the same over the last 30 s.
- **1% low:** the frame rate of the single frame time on the boundary of the slowest 1% of the frames
  of those 30 s, as RivaTuner's default (linear percentile) mode defines it. It needs 100 frames.
  RivaTuner computes it over its benchmark session or ring buffer, not over 30 s, so the two numbers
  differ.
- Pauses over 2 s (loading, minimized) are not frames. Any lost event or buffer drops the history, so
  a gap does not look like a stutter.
- **Frame generation:** what is counted is presents. Frames generated by DLSS or FSR 3 inside the game
  are presented through DXGI and so are included. Generation done in the display driver (AMD Fluid
  Motion Frames, NVIDIA Smooth Motion, hardware flip metering) does not reach these events, so only
  the game's own presents are counted. Not verified on hardware.
- **Limits:** 64 processes (a new one only replaces one that has been silent for 1 s), 4 streams per
  process, 8192 frames per stream (above 273 FPS the window is shorter than 30 s). The frame carries
  the 8 processes with the highest FPS.

**Session.** `SideDeck.Sensors.Fps`, 64 KB buffers, 8 to 64 of them (4 MB at most), flushed every
second. It exists only while a pipe client is connected. It is stopped on idle, stop and shutdown; one
left by a crash is stopped by that exact name when the service starts and before starting again. A
failed or externally stopped session is retried after 5 s, doubling up to 5 minutes. CPU readings and
FPS have separate states: an unsupported CPU still gets FPS.

**Cost (estimate, not measured).** About 3 events per presented frame across all programs; a game at
144 FPS with a normal desktop gives a few hundred to about a thousand events per second, well under 1%
of one core. The session runs whenever SideDeck is running, not only during games.

**In the app.** The service runs in session 0 and cannot see the foreground window, so the app picks:
the entry whose pid owns the foreground window, named from a process list snapshot. This is the only
FPS source: with no such entry the value is empty, never zero and never another process's. Presents
made by a child process of the foreground application are **not** attributed to it
(walking parent pids would give the desktop every game Explorer launched).

**Games only.** The app shows FPS only for a game in the foreground, so the desktop shows none
(`src-tauri/src/sensors/gate.rs`; the service is not involved). In order:

1. Never for a fixed list of programs that are not games: browsers, Explorer and shell hosts,
   terminals, SideDeck, animated wallpapers, video players, chat apps and launchers.
2. Yes if Windows knows the executable as a game: its file name matches that of a
   `MatchedExeFullPath` under `HKCU\System\GameConfigStore\Children` (read only, at most once a
   minute, when the foreground process changes).
3. Yes if its window covers its whole monitor (exclusive or borderless full screen). A maximized
   window with a title bar or sizing border does not count, also with an auto-hidden taskbar.
4. Otherwise no value.

When the game's entry is missing for a moment (a loading hitch), the app repeats its last values for
at most 2 samples, only for that same process and while the service still reports OK.

An accepted process stays accepted while it is in the foreground. Limits: a windowed game Windows does
not know shows "--"; a program not on the list counts
when it is full screen; matching is by file name, so a generic name such as `javaw.exe` (listed for
Minecraft) accepts every program of that name.

**What the service sees and sends.** ETW gives it, for every process of every user, when it presents
(with window and swap chain addresses, which are used as opaque keys). It does not see frame contents,
window titles or input, and it sends only pids and frame rates. Any interactive user of the PC can read
the pipe, so another logged-in user can learn which pids are rendering and how fast.

### Threat model

| Threat                                           | Answer                                                                                       |
| ------------------------------------------------ | -------------------------------------------------------------------------------------------- |
| A user process asks the service to do something  | There is no input: outbound pipe, no parameters, no control codes besides stop and shutdown  |
| The tablet reaches the service                   | It cannot; only the app reads the pipe, and remote pipe clients are rejected                 |
| Replacing the exe or DLL to gain SYSTEM          | Program Files only, quoted service path, DLL signature, imports and loads from System32      |
| Another program poses as the service             | Server pid check against the SCM; first-instance flag                                        |
| A program takes the pipe name before the service | The service retries; the app ignores the impostor (sensors unavailable)                      |
| A client stops reading or takes every instance   | Write timeout. A local program can still deny the sensors to others; accepted                |
| A program holds `Access_PCI`                     | Temperature samples are skipped                                                              |
| Forged or malformed ETW events                   | Payload lengths are checked, memory is bounded; a forger can only distort the numbers        |
| A user makes the service trace by connecting     | Fixed providers and filters, nothing is taken from the client; accepted                      |
| Bugs in PawnIO itself                            | Out of our hands; any administrator process can already open it. Only the signed module runs |

The mutex is created with full access for everyone, as other monitoring tools do and expect.

## Installation

One NSIS installer, per-machine only (`installMode: perMachine`): it always asks for elevation and
installs under Program Files, and refuses any other folder, because the service runs as SYSTEM from
there and the installer runs programs from there. The directory page explains this and keeps the
Install button disabled for any other folder; silent and passive installs, which skip the page,
are refused when the installation starts (both use `windows/install-dir.nsh`). A per-user mode was
dropped: it could not include the service. There is no in-place migration of a per-user copy from
earlier builds (none was released); the installer only tells the user to remove it, because nothing in a user-writable folder
may run elevated.

`scripts/prepare-bundle.mjs` (Tauri's `beforeBundleCommand`) builds the service and fetches the
PawnIO setup pinned in `src-tauri/sensors-ipc/pawnio.pin` (version, URL, SHA-256; publisher checked
with Authenticode) into `src-tauri/bundle-extras`. `windows/hooks.nsh` adds them and the notices.

| Installed file            | What it is                                   |
| ------------------------- | -------------------------------------------- |
| `sidedeck.exe`            | The app                                      |
| `sidedeck-sensors.exe`    | The service                                  |
| `pawnio\PawnIO_setup.exe` | Official setup, unmodified                   |
| `licenses\`               | Notices, licences and the PawnIO module code |

**Install, repair, upgrade.** After the app's files, the installer stages the new service as
`sidedeck-sensors-setup.exe` and runs its `setup-install`, which:

1. Reads the registered `SideDeckSensors`. It is touched only if it is what SideDeck registers:
   LocalSystem, own process, `"<...>\sidedeck-sensors.exe" service` under Program Files. Anything else
   is left alone and reported.
2. Stops it and waits for its process to end. If it does not end, nothing changes.
3. Sets the old exe aside, copies itself to `sidedeck-sensors.exe`, creates or reconfigures the
   service (path, display name, hardening, restart after a crash: after 5 s and 30 s, counted per day)
   and starts it.
4. If any of that fails, puts the old exe and registration back and starts it again (a failed first
   install leaves no service).
5. Removes what a hand-made install left in `%ProgramFiles%\SideDeck Sensors`: only
   `sidedeck-sensors.exe`, `sidedeck-sensors.old` and `sidedeck-sensors-probe.exe`, and the folder if
   then empty.

Then `setup-pawnio`: nothing on a CPU the service cannot read, or with the same or a newer PawnIO
installed. Otherwise it opens the bundled setup denying writes, checks the SHA-256 and the publisher,
and runs it with `-install -silent` (0 done, 3010 restart needed, anything else failed). A failure of
the service or of PawnIO is reported and never aborts the installation. PawnIO is never uninstalled.

**Uninstall.** Once the app's files are gone, `setup-remove` stops and deletes the service (same
ownership check), then the files above are deleted by name. An update keeps everything.

**From the app.** The editor's status shows a missing or outdated service (button: opens the releases
page) and, with the service present on a readable CPU, a missing or outdated PawnIO. That button
elevates, through the usual Windows prompt, only `pawnio\PawnIO_setup.exe` next to the app, only if
that resolves to somewhere under Program Files and has the pinned hash, with the same fixed arguments;
otherwise it opens <https://pawnio.eu>. No command takes input, and the panel server cannot reach them.

**What runs elevated**, and why a normal user cannot substitute it:

| Program                                 | Run from                 | Guard                                                   |
| --------------------------------------- | ------------------------ | ------------------------------------------------------- |
| Installer (NSIS and its plugins)        | where it was downloaded  | None beyond NSIS: unsigned, plugins unpack in temp      |
| `setup-install` / `-pawnio` / `-remove` | the install folder       | Program Files only, checked by both sides; no arguments |
| PawnIO setup                            | `pawnio\` in that folder | Program Files, pinned SHA-256, publisher                |
| The service                             | that folder              | Program Files only, quoted path                         |
| `netsh`                                 | System32                 | Fixed rule names                                        |

Program Files is trusted as Windows protects it; a subfolder whose permissions an administrator has
loosened is not detected.

### Working on the service by hand (developers)

After installing once, replace the service from an elevated prompt:

```
cargo build --release -p sidedeck-sensors          (in src-tauri, not elevated)
sc stop SideDeckSensors
copy /y target\release\sidedeck-sensors.exe "%ProgramFiles%\SideDeck\"
sc start SideDeckSensors
```

`sidedeck-sensors.exe install` and `uninstall` (from under Program Files) register and remove the
service without the installer.

**Testing the frame measurement** (elevated prompt). Prints pid, FPS, average and 1% low every second
for the given time, with its own session (`SideDeck.Sensors.FpsProbe`), and does not touch the service.
Like the service it only runs from under Program Files, because it runs elevated:

```
copy /y target\release\sidedeck-sensors.exe "%ProgramFiles%\SideDeck\sidedeck-sensors-probe.exe"
"%ProgramFiles%\SideDeck\sidedeck-sensors-probe.exe" probe-fps 20
```

A session left behind by a killed probe can be removed with
`logman stop SideDeck.Sensors.FpsProbe -ets`.

## Data sources

### Native sensors (always on)

SideDeck reads what Windows and the display driver expose without drivers or admin rights:

- **NVIDIA GPU** through NVML. `nvml.dll` is loaded at runtime (not linked) from System32 or
  `C:\Program Files\NVIDIA Corporation\NVSMI`, never from the search path, so machines without an
  NVIDIA GPU just report no native GPU. With several GPUs the one with the most VRAM is used. Fields:
  name, temperature, utilization, graphics/memory clocks, power (mW to W), VRAM used/total, fan %,
  fan RPM (`nvmlDeviceGetFanSpeedRPM`, only on drivers that have it) and the clock throttle reasons,
  mapped as `limits.power` = software power cap or hardware power brake, `limits.temp` = software or
  hardware thermal slowdown, `limits.noLoad` = GPU idle. NVML exposes no voltage limit, so
  `limits.voltage` stays `null` unless another source provides it. NVML is initialized once; if it
  stops answering it is re-initialized after a 30 s pause.
- **Other GPUs (AMD, Intel; experimental)** through what Windows offers to any program, only while
  NVML has no GPU to give. No vendor library is loaded and nothing is shipped:
  - Adapter list from DXGI. Software, remote, indirect display and paravirtualized adapters are
    ignored. A discrete GPU wins over an integrated one (the hybrid flags of laptops, else the most
    dedicated memory), ties by LUID. The choice is kept until DXGI says the adapter list changed or
    the adapter stops answering (then a 30 s pause), so a driver reset or removal is picked up.
  - Load from `D3DKMTQueryStatistics`: the running time of every GPU node between two ticks, and
    the busiest one is the load, which is what Task Manager shows (engines run in parallel, so
    they are not added up). The first tick has no load. It gives the same figures as the
    `GPU Engine` performance counters without their one-second setup, their dependence on the
    counter registry or the parsing of one instance per process and engine, although a read of the
    counters is somewhat quicker (about 1.5 ms against 4 ms with 14 nodes).
  - Used VRAM from the same call: resident bytes of each memory segment; aperture segments are
    system memory, the others the GPU's own. A discrete GPU shows dedicated used and total (DXGI's
    total leaves out what the driver reserves, so it is slightly under the card's size). An
    integrated one, meaning under 1 GiB of dedicated memory, shows dedicated plus shared for both,
    since its small carve-out alone would look permanently full.
  - Temperature, fan rpm and memory clock from `D3DKMTQueryAdapterInfo`
    (`KMTQAITYPE_ADAPTERPERFDATA`, limits from `..._CAPS`), core clock from
    `KMTQAITYPE_NODEPERFDATA` of the 3D node. They need a WDDM 2.4 driver that fills them in. 0, or
    a value beyond the driver's limits (by over a quarter for clocks and fan), is shown as `--`.
    The exception is a stopped fan (zero-rpm mode): when the driver states the fan's maximum speed,
    0 rpm is a real reading and shows as 0.
  - Not available: power in watts (Windows only has a percentage of the card's limit, which is
    never shown as watts), fan percentage and limit reasons. Hot spot and memory temperatures are
    not read either. Vendor libraries (ADLX for AMD, IGCL or Level Zero for Intel) could add them.
  - While experimental, that is for a non-NVIDIA adapter, these GPU fields rank below
    LibreHardwareMonitor and Afterburner and only fill what they leave out. `sources.gpuExperimental`
    is true when a shown GPU value (the name aside) comes from them, and the editor then says so.
    On an NVIDIA card read this way because NVML gives nothing, they rank as native ones.
  - Known unknown: on hybrid laptops, polling every second may keep the discrete GPU awake. This
    has not been measured.
- **CPU load** (total and per hardware thread) from `NtQuerySystemInformation`
  (`SystemProcessorPerformanceInformation`): load is the busy share of the time elapsed between two
  ticks, `(kernel + user - idle) / (kernel + user)`, so the first tick has no load.
- **CPU clock** from the PDH counters `\Processor Information(_Total)\% Processor Performance` times
  `\Processor Frequency` (opened with `PdhAddEnglishCounterW`, independent of the Windows language).
  Per-thread clocks are not available natively.
- **RAM** from `GlobalMemoryStatusEx`; CPU and GPU names from the registry.
- CPU temperature and power need a kernel driver: they come from the sensor service (below) or, if
  it is not there, from the optional sources.

### LibreHardwareMonitor (optional)

If LibreHardwareMonitor is running with Options > Remote Web Server enabled, SideDeck reads
`http://127.0.0.1:<lhmPort>/data.json` (default 8085, `sensors.lhmPort`). Only `127.0.0.1` is
contacted, with a short timeout, no redirects (anything but `200` is rejected) and a 4 MiB body cap.
The web server was chosen over WMI because it needs no COM apartment. The tree is
`hardware > category (Temperatures, Load, Clocks, Powers, Fans, Controls, SmallData...) > sensor`
with values such as `"45.5 °C"` (decimal comma and thousands separators are handled). A hardware node
with `GPU ...` sensors is a GPU (the one with the most `GPU Memory Total` wins), one with `CPU ...`
sensors is the CPU. Mapped: CPU package temperature (`CPU Package`, else `Core (Tctl/Tdie)`, else
`Core Max`), CPU package power, CPU total load, and every GPU field. A failed attempt is not retried
for 5 s, so LHM not running costs almost nothing.

LHM is read on its own thread, so it never delays the sampler: each tick takes the latest reading
and asks for the next one (one request at a time). Its values are therefore one tick old, and are
dropped after 3 s.

### Publishing schedule

Snapshots are published once per second on fixed deadlines, each counted from the previous one.
The sources are sampled 100 ms ahead of the deadline and the send waits for it, so the beat does not
depend on how long they take. After a stall of more than a period (suspend) the schedule starts
over instead of sending the missed snapshots in a burst.

### Merging

Each field is taken from the first source that has a value: native, then the sensor service, then
LibreHardwareMonitor, then Afterburner (so CPU temperature/power come from the service, else LHM,
else Afterburner). The exception is the GPU read through Windows from a non-NVIDIA adapter, which is
experimental and ranks below Afterburner. Per-thread entries are merged by index. On a PC with several GPUs
LibreHardwareMonitor or Afterburner may be looking at another one than SideDeck, and the fields
they fill would then be that one's. The registry names are the last resort. FPS, average and 1% low
come from the sensor service for the foreground process and from no other source. `sources` tells
which sources currently answer; the optional ones can be disabled in `config.json`:

```json
"sensors": { "lhmEnabled": true, "lhmPort": 8085, "afterburnerEnabled": true }
```

### MSI Afterburner shared memory (optional)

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

After the entries, `numGpuEntries` GPU entries of `gpuEntrySize` bytes follow (offset
`headerSize + numEntries * entryHeaderSize`). Each starts with five `char[260]` strings: `gpuId`,
`family`, `device` (marketing name, e.g. `NVIDIA GeForce RTX 3080`), `driver`, `BIOS`, followed by
`u32 memAmount` (seen as 0). SideDeck uses `device` as the GPU name and falls back to the display
adapter `DriverDesc` in the registry.

Entries named `CPU<n> temperature|usage|clock|power` are per hardware thread; their `gpu index` field is
the thread index (0-15), not a GPU. Aggregate CPU entries use `0xFFFFFFFF`. Only the entries whose
`gpu index` is 0 and whose name has no `CPU` prefix are GPU readings.

Source names seen: `GPU temperature`, `GPU usage`, `FB usage`, `VID usage`, `BUS usage`,
`Memory usage` (VRAM, MB), `Core clock`, `Memory clock`, `Power` (W), `Fan speed`, `Fan speed 2`,
`Fan tachometer`, `Fan tachometer 2`, `Temp limit`, `Power limit`, `Voltage limit`, `No load limit`
(0/1 flags), `CPU temperature`, `CPU usage`, `CPU clock`, `CPU power`, `CPUn temperature/usage/clock/power`
(per thread, n = 1..16), `RAM usage` (MB), `Commit charge`. Unit strings are ANSI (the degree sign is `0xB0`).

## Keyboard actions (SendInput notes)

- Media and navigation keys need `KEYEVENTF_EXTENDEDKEY`: VK `0x21-0x28`, `0x2D`, `0x2E`,
  `0x5B-0x5D`, `0x2C`, `0x6F`, `0x90`, `0xA3`, `0xA5`, `0xA6-0xB3`.
- Media virtual keys: play/pause `0xB3`, next `0xB0`, previous `0xB1`, stop `0xB2`, volume up `0xAF`,
  volume down `0xAE`, mute `0xAD`.
- Text is `KEYEVENTF_UNICODE` (`VK_PACKET`), one code unit per `SendInput` call, waiting for the target in between.
- The `INPUT` struct is 40 bytes on x64; the union must include `MOUSEINPUT` to get that size.

## Updater

The PC app updates itself from Rust (`src-tauri/src/update/`); the webview has no updater permission
and passes no URL, path, version or argument, and the panel server and the tablet cannot reach it.

- **On or off.** It is on only in a release build whose `plugins.updater.pubkey` is a real minisign key.
  With the placeholder, or in development builds, no request is made and the manual check says updates
  are not available.
- **When.** 5 s after startup and then once a day (the app stays in the tray for days), unless turned
  off in Settings; also on demand. A found version adds "Update to X" at the top of the tray menu
  and a banner in the editor ("Later" hides the banner until a newer version or the next start). No
  popups.
- **What is trusted.** The feed is read over HTTPS only. The installer must carry a minisign signature
  of the configured key that also names its version (`requireSignedVersion`), and only versions newer
  than the running one are offered, so a tampered feed cannot bring back an old release.
- **Verification to launch.** The installer is written to a new randomly named folder under the
  user's temporary folder, with a permission list that lets no one open the file for writing, not even
  its owner. It is reopened sharing only reads (no write, rename or delete, for it or its folders),
  checked to be the same file, and the signature is verified on the bytes read through that handle.
  The handle stays open until the elevated installer has loaded itself.
- **Install.** `runas` (the Windows prompt) with the fixed arguments `/P /UPDATE /R`: passive progress,
  the sensor service is replaced and the firewall rules are kept, and the app is started again as the
  user. Declining the prompt changes nothing and can be retried.

The private key must never be committed; see [releasing.md](releasing.md).

Releasing (installer, signed APK, checksums) is described in [releasing.md](releasing.md).
