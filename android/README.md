# SideDeck Android app

Thin Kotlin app (no AndroidX, no Compose, no runtime dependencies) that shows the panel served by
the PC app in a fullscreen immersive WebView. USB mode only for now: the PC app runs
`adb reverse tcp:PORT tcp:PORT`, so the tablet reaches the panel at `http://localhost:PORT/`
(default port 47130). Wi-Fi pairing with TLS pinning arrives in a later phase.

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

- **Single origin.** Navigation and subresource requests outside `http://localhost|127.0.0.1:PORT` are
  blocked (nothing is opened externally). No file or content access, mixed content never, Safe Browsing
  on. The network security config allows cleartext only for `localhost` and `127.0.0.1`.
- **Minimal manifest.** Only the `INTERNET` permission; `allowBackup=false` and the data extraction rules
  exclude everything (the pairing token lives in the WebView storage). The only exported components are
  the launcher activity and the disabled-by-default home alias.
- **JS bridge.** `window.SideDeck.setScreenOn(bool)` is the only bridge method and it is honoured only
  while the page is the panel origin. The panel calls it so the screen stays on while the panel is
  shown and the device can sleep while it is black (PC locked or disconnected). In a plain browser
  the bridge does not exist and the call is skipped.
- **Waiting screen.** If the panel cannot be loaded (PC app closed, no `adb reverse`), a native black
  "waiting for the PC" screen is shown (pixel shifted every minute) and loading is retried with backoff
  (1 s up to 15 s, and immediately when the app comes back to the foreground).
- **Settings.** Press Back or hold three fingers on the screen for two seconds (or use the button of the
  waiting screen): panel port, screen type (first-run OLED/AMOLED question; the burn-in warning is shown
  for OLED), optional launcher (HOME) mode and a battery charge-limit hint.
- **Launcher mode.** `HomeAlias` is an `activity-alias` with the HOME category, disabled by default and
  toggled from the settings. After enabling it, press Home and choose SideDeck.
