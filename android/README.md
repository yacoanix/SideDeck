# SideDeck Android app

Thin Kotlin app (no AndroidX, no Compose; the only runtime dependency is ZXing core for the pairing QR) that shows the panel served by
the PC app in a fullscreen immersive WebView. Two connection modes (Settings > Connection):

- **USB** (default): the PC app runs `adb reverse tcp:PORT tcp:PORT`, so the tablet reaches the panel at
  `https://localhost:PORT/` (default port 47130), over TLS with the PC's certificate **pinned by its SHA-256
  fingerprint**, exactly like Wi-Fi. Until the tablet is paired (Settings > Pair over USB, or the Pair button of the
  waiting screen) nothing is loaded: with the cable out, another app on the tablet could listen on that loopback port.
  Pairing is a native screen: it reads the fingerprint (compare it with the editor, Devices tab), takes the code with its
  4-character tag (`123456-K7QF`) and checks the tag against the certificate before it sends the code: on a
  mismatch nothing is sent. The PC's `certProof` is then verified before anything is stored.
- **Wi-Fi**: the panel is loaded from `https://<pc ip>:<lanPort>/` (default 47132) with the PC's self-signed
  certificate **pinned by its SHA-256 fingerprint**. Turn on Wi-Fi mode in the PC editor first (Windows must call
  the network Private), then Settings > Set up Wi-Fi: _Search PC_ (UDP discovery) or type `IP[:port]`, compare the
  fingerprint shown with the editor's, type the pairing code with its tag. The tablet checks the tag against the certificate before it
  sends the code (nothing is sent on a mismatch). See `docs/architecture.md`, _Wi-Fi mode_.

**Scan QR**, on both pairing screens, replaces the typing: one scan of the QR the editor shows with a new code pairs
USB and, while Wi-Fi mode is on and reachable, Wi-Fi (see _QR pairing_ in `docs/architecture.md`).

- `applicationId` / namespace: `io.github.yacoanix.sidedeck` (the GitHub owner path, same convention as
  the repository). `minSdk 26`, `targetSdk 35`, tested on a Galaxy Tab A7 Lite (Android 11+).
- `versionName` / `versionCode` live in `app/build.gradle.kts` and are edited by
  `scripts/bump-version.mjs` (`pnpm version:check` verifies them).

## Build

Requirements: JDK 17 and the Android SDK (platform 35, build-tools 35.0.0). Point Gradle at the SDK
with `ANDROID_HOME` or an untracked `android/local.properties` (`sdk.dir=...`).

```
cd android
./gradlew assembleDebug testDebugUnitTest lint
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

Release builds are unsigned unless the four `SIDEDECK_*` signing variables are set: keystores never live
in the repository. The release workflow sets them from repository secrets, see
[docs/releasing.md](../docs/releasing.md).

## Behaviour

- **Single origin.** Navigation and subresource requests outside the origin of the current mode
  (`https://localhost|127.0.0.1:PORT` in USB mode, `https://<paired host>:<port>` in Wi-Fi mode) are blocked
  (nothing is opened externally). `onReceivedSslError` proceeds only for that origin and only when the
  certificate's SHA-256 equals the pinned fingerprint; anything else (another app on the loopback port, another PC)
  is cancelled and a certificate warning is shown. No file or content access, mixed content never, Safe Browsing
  on, DOM storage off. The network security config allows no cleartext traffic at all.
- **Token storage.** Both pairings (fingerprint, token; Wi-Fi also host and port) live in app-private
  `SharedPreferences` (excluded from backup and device transfer). The tokens are sealed with an AES-256-GCM key in the
  Android Keystore (`TokenVault`, platform API only, no AndroidX); if the Keystore is unusable nothing is stored
  (never a plaintext fallback). A Wi-Fi token written in the clear by an earlier beta is sealed in place on first
  read. The WebView never stores a token. "Forget" deletes the pairing.
- **Upgrading from an earlier beta.** The old USB token lived in the WebView's localStorage, readable by whatever page
  the loopback port served. It is **not migrated** (reading it would mean loading an unpinned page): on first start
  the app wipes the WebView storage and the tablet must be paired again over USB. Revoke the old device in the PC
  editor (Devices tab).
- **Fallback.** In USB mode, with a Wi-Fi pairing and the setting on (default), a failed loopback load alternates
  between the cable and Wi-Fi on every retry.
- **Minimal manifest.** `INTERNET`, `ACCESS_NETWORK_STATE` (broadcast address for discovery) and `CAMERA`
  (optional, asked only when "Scan QR" is tapped; the WebView is never granted it); for waking on unlock
  `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_CONNECTED_DEVICE`, `CHANGE_NETWORK_STATE` (required by that service type;
  the app changes no network), `WAKE_LOCK`, `TURN_SCREEN_ON` and `POST_NOTIFICATIONS` (asked once in Wi-Fi mode); `allowBackup=false` and the data extraction rules
  exclude everything (the tokens live in the app preferences, sealed). The only exported components are
  the launcher activity and the disabled-by-default home alias.
- **JS bridge.** `window.SideDeck` has `setScreenOn(bool)`, `setKeepAwake(bool)`, `setBrightness(percent)`, `setSmoothMotion(bool)`, `setPcLocked(bool)`, `getToken()` (the device token, in both modes, only
  while the main frame is the pinned https origin) and `tokenRejected()` (forgets a revoked token and goes back to
  the pairing screen); all are honoured only while the page is the panel origin. The panel keeps the screen on while it is
  shown; with the PC locked it goes black and the backlight dims; without a connection it shows a message at normal
  brightness and stops keeping the screen on after 10 minutes. A brightness fixed on the PC is applied as a window
  override only. See _Burn-in protection and screen brightness_ in `docs/architecture.md`. In a plain browser
  the bridge does not exist and the calls are skipped.
- **Frame rate.** The window asks for 20 fps to save CPU. A touch lifts the cap before the page sees it, and
  `setSmoothMotion` does the same while the panel changes page by itself; it returns (to 20 fps, or 10 while saving
  power) 600 ms after the last finger and slide ended (a slide never reported as finished is cut off after 2 s).
- **Power saving.** Switch _Save power when the charger cannot keep up_, on by default. Every 30 s while in front
  the app reads the battery (`PowerSaver`): plugged in but losing charge for 5 minutes (current, or the level where
  the device reports no current), or on battery at 30 % or less, the frame cap goes to 10 fps and the page is told
  to draw in at most ten steps a second. It goes back after a gain of 2 points, with a clearly stronger charger, when
  full, or at 35 % on battery. Brightness is never touched. Logs: `adb logcat -s SideDeckPower`.
- **Waking on unlock (Wi-Fi).** When the screen goes off with the panel in front, `PanelWakeService` listens for
  the PC and turns the screen on after a lock and unlock; a swipe lock is removed, a PIN is left to Android. It shows
  a quiet "Waiting for you to unlock the PC" notification, needs notifications to be allowed, and on battery gives
  up after 2 hours. Switch: _Wake up when the PC is unlocked_, on by default. Some systems kill background apps
  aggressively: if it stops waking, set the app's battery use to unrestricted. Details in
  `docs/architecture.md`, _Waking the tablet over Wi-Fi_. Logs: `adb logcat -s SideDeckWake`.
- **Waiting screen.** If the panel cannot be loaded (PC app closed, no `adb reverse`), a native black
  "waiting for the PC" screen is shown (pixel shifted one pixel at a time) and loading is retried with backoff
  (1 s up to 15 s, and immediately when the app comes back to the foreground).
- **Settings.** Press Back or hold three fingers on the screen for two seconds (or use the button of the
  waiting screen): panel port, USB or Wi-Fi mode and their pairings, screen type (first-run OLED/AMOLED question; the burn-in warning is shown
  for OLED), optional launcher (HOME) mode and a battery charge-limit hint.
- **Launcher mode.** `HomeAlias` is an `activity-alias` with the HOME category, disabled by default and
  toggled from the settings. After enabling it, press Home and choose SideDeck.
