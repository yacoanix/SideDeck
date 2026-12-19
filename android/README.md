# SideDeck Android app

Placeholder. The Android app is a thin Kotlin launcher that opens a fullscreen WebView pointing
at the panel served by the PC app (see `../panel`). The real Gradle project comes in phase 5.

`app/build.gradle.kts` currently only holds `versionCode` / `versionName`, which
`scripts/bump-version.mjs` edits.
