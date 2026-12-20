# SideDeck Android app

Thin Kotlin app (no AndroidX, no Compose, no runtime dependencies) that shows the panel served by
the PC app in a fullscreen immersive WebView. Two connection modes (Settings > Connection):

- **USB** (default): the PC app runs `adb reverse tcp:PORT tcp:PORT`, so the tablet reaches the panel at
  `http://localhost:PORT/` (default port 47130).
- **Wi-Fi**: the panel is loaded from `https://<pc ip>:<lanPort>/` (default 47132) with the PC's self-signed
  certificate **pinned by its SHA-256 fingerprint**. Turn on Wi-Fi mode in the PC editor first (Windows must call
  the network Private), then Settings > Set up Wi-Fi: _Search PC_ (UDP discovery) or type `IP[:port]`, compare the
  fingerprint shown with the editor's, type the pairing code. The PC proves with `certProof` that it owns the code
  and that certificate before anything is stored. See `docs/architecture.md`, _Wi-Fi mode_.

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

Release builds are unsigned on purpose: keystores never live in the repository.

## Behaviour

- **Single origin.** Navigation and subresource requests outside the origin of the current mode
  (`http://localhost|127.0.0.1:PORT`, or `https://<paired host>:<port>` in Wi-Fi mode) are blocked (nothing is
  opened externally). In Wi-Fi mode `onReceivedSslError` proceeds only when the certificate's SHA-256 equals the
  pinned fingerprint and the host is the paired one; anything else is cancelled and a certificate warning is shown. No file or content access, mixed content never, Safe Browsing
  on. The network security config allows cleartext only for `localhost` and `127.0.0.1`.
- **Wi-Fi storage.** The pairing (host, port, fingerprint, token) is kept in app-private `SharedPreferences`
  (`MODE_PRIVATE`, excluded from backup and device transfer). EncryptedSharedPreferences would need AndroidX, which
  the app avoids, so the token is not encrypted at rest beyond Android's app sandbox. "Forget this PC" deletes it.
- **Fallback.** In USB mode, with a Wi-Fi pairing and the setting on (default), a failed loopback load alternates
  between the cable and Wi-Fi on every retry.
- **Minimal manifest.** `INTERNET` and `ACCESS_NETWORK_STATE` (broadcast address for discovery); `allowBackup=false` and the data extraction rules
  exclude everything (the pairing token lives in the WebView storage). The only exported components are
  the launcher activity and the disabled-by-default home alias.
- **JS bridge.** `window.SideDeck` has `setScreenOn(bool)`, `getToken()` (the Wi-Fi token, only on the pinned
  https origin, empty over USB) and `tokenRejected()` (forgets a revoked Wi-Fi token); all are honoured only
  while the page is the panel origin. The panel calls it so the screen stays on while the panel is
  shown and the device can sleep while it is black (PC locked or disconnected). In a plain browser
  the bridge does not exist and the call is skipped.
- **Waiting screen.** If the panel cannot be loaded (PC app closed, no `adb reverse`), a native black
  "waiting for the PC" screen is shown (pixel shifted every minute) and loading is retried with backoff
  (1 s up to 15 s, and immediately when the app comes back to the foreground).
- **Settings.** Press Back or hold three fingers on the screen for two seconds (or use the button of the
  waiting screen): panel port, USB or Wi-Fi mode and Wi-Fi setup, screen type (first-run OLED/AMOLED question; the burn-in warning is shown
  for OLED), optional launcher (HOME) mode and a battery charge-limit hint.
- **Launcher mode.** `HomeAlias` is an `activity-alias` with the HOME category, disabled by default and
  toggled from the settings. After enabling it, press Home and choose SideDeck.
