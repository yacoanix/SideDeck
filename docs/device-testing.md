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

## Render cost on the tablet (Galaxy Tab A7 Lite, WebView 159)

Measured with a bare WebView showing one 60 px square moving with a CSS transform, and the same page in
Chrome: both cost about 100% of one core at 55 fps (about 2% per frame per second), whatever the host app
does. Rendering at half resolution, software or hardware layers, RGB_565 or dropping the window background
changed nothing, so the cost is per frame, not per pixel. The only host-side lever is the frame rate: the
activity asks for a 20 fps render rate (`WindowManager.LayoutParams.preferredRefreshRate`), which the system
enforces even on a 60 Hz-only display (confirmed on the tablet: about 19-20 fps). A page that is not
animating produces no frames, so the cap costs nothing when idle.

Default sensors page, app plus WebView renderer, as a percentage of one core:

| Render rate | Continuous                    | Smooth       | Off          |
| ----------- | ----------------------------- | ------------ | ------------ |
| 30 fps      | ~164                          | ~117         | ~12          |
| 20 fps      | ~115 (estimate, not measured) | not measured | not measured |

An earlier figure of about 100% for continuous at 30 fps came from a lighter page.
