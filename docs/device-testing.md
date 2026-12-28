# Device testing (development builds only)

Automated tests can pair the tablet without opening the editor window. This helper exists only
in debug builds (`#[cfg(debug_assertions)]`, module `src-tauri/src/devpair.rs`); release builds do
not contain it. It adds no endpoint and writes no file.

## Getting a pairing code

- Every code shown by **Add device** in the editor's Devices tab is also printed to stdout:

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

### Sensors page, cheaper frames (dark theme, continuous)

Measured in the tablet's **Chrome**, not in the app: Chrome draws at about 60 fps (the app asks for 20),
so compare rows with each other, not with the table above. A local mock served the panel and replayed
fixed 1 Hz recordings (simulated: a quiet PC with small noise, and a game). Chrome browser, renderer
and GPU processes, percentage of one core, `top -b -d 10 -n 3` without its first sample, mean of
three alternated runs; frames from `dumpsys SurfaceFlinger --timestats`.

| Recording | Before        | After         | surfaceflinger, before / after |
| --------- | ------------- | ------------- | ------------------------------ |
| Quiet     | 186 at 60 fps | 123 at 55 fps | 32 / 31                        |
| Gaming    | 221 at 59 fps | 163 at 59 fps | 35 / 34                        |

The frame rate barely changes: with a value moving every second there is always something to animate.
The gain is in what each frame costs:

- Card clipping (`clip-path` instead of `overflow: hidden`): gaming 225 to 182, GPU process 101 to 70.
- Not animating moves under one device pixel: in 40 s of the quiet recording, needle transitions
  started fell from 42 to 14 and bar transitions from 531 to 118 (gaming: 76 to 35, 748 to 557).

With frozen data, screenshots before and after are identical pixel for pixel in every theme (hi-fi:
99 pixels differ by one level).

Options that change what is seen, **not applied** (one run each, on top of the changes above):

| Option                                                | Quiet (123)   | Gaming (163)  |
| ----------------------------------------------------- | ------------- | ------------- |
| Numbers jump to the new value instead of rolling      | 81 at 50 fps  | 137 at 58 fps |
| The existing "Smooth" animation mode                  | 74 at 35 fps  | 106 at 36 fps |
| Move only from three device pixels on                 | 102 at 32 fps | 131 at 61 fps |
| Dark needle on a layer of its own (bitmap, as themed) | 126 at 57 fps | 151 at 58 fps |

Not verified: the gain inside the app's own WebView at 20 fps.

### Small moves in steps, and power saving

A change of 16 device pixels (or digits) or less is now written in up to 16 steps instead of being
animated on every frame. Measured on the tablet with a throwaway copy of the app (its own
`applicationId`) against a mock PC, dark theme, one 60 s run each, percentage of one core for app plus
WebView renderer and frames per second. **The system gave that copy a 60 fps override although its
window asked for 20** (the installed app does get 20), so compare the columns with each other; the
figures at 20 fps are not measured.

| Recording                       | Before    | Steps     | Steps and power saving |
| ------------------------------- | --------- | --------- | ---------------------- |
| Quiet, clock readings jittering | 194 at 60 | 130 at 27 | 72 at 10               |
| Quiet, steady clock readings    | 176 at 60 | 45 at 6   | 53 at 7                |
| Gaming                          | 224 at 60 | 163 at 38 | 89 at 10               |

Before measuring, check `adb logcat -b events` for a system app that keeps crashing and restarting:
it costs far more than the panel and hides what a change gains.
