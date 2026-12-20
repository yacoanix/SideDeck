# Device testing (development builds only)

Automated tests can pair the tablet without opening the editor window. This helper exists only
in debug builds (`#[cfg(debug_assertions)]`, module `src-tauri/src/devpair.rs`); release builds do
not contain it. It adds no endpoint and writes no file.

## Getting a pairing code

- Every code generated from the editor's Devices tab is also printed to stdout:

  ```
  [dev] pairing code (editor): 123456-K7QF (expires in 120s)
  [dev] tls sha256 fingerprint: AB:CD:...
  ```

  The part after the dash is the tag typed on the tablet together with the code.

- Without the editor, set `SIDEDECK_DEV_PAIR` to `usb` or `wifi` before starting the app. A code
  is generated right after startup through the same code path as the editor (same expiry and
  lockout) and printed with that mode label. Other values are ignored with a warning.

  ```bash
  SIDEDECK_DEV_PAIR=usb pnpm tauri dev
  ```

Compare the printed fingerprint with the one the tablet shows before trusting it.

## Building the Android app

The repository has no `local.properties`, so Gradle needs the SDK location from the environment:
set `ANDROID_HOME` to your Android SDK folder before running `./gradlew` in `android/`.
