# Releasing SideDeck

The `Release` workflow (`.github/workflows/release.yml`) runs when a `vX.Y.Z` (or `vX.Y.Z-beta.N`) tag
is pushed. It builds the Windows NSIS installer and the signed Android APK, attaches both, the update feed and
`SHA256SUMS.txt` to a draft GitHub release, and publishes it only if every step succeeded.

## One-time setup (maintainer)

### 1. Create the Android signing keystore

Run this **outside the repository** (JDK 17 ships `keytool`). Pick a strong password when asked; a
PKCS12 keystore uses the same password for the store and the key.

```
keytool -genkeypair -v -storetype PKCS12 -keystore sidedeck-release.jks -alias sidedeck -keyalg RSA -keysize 4096 -validity 10000
```

**Back up the keystore file and its password** in at least two safe places (for example a password
manager and an offline drive). Android only installs an update signed with the same key: if the keystore
or the password is lost, no existing installation can ever be updated again (users would have to
uninstall, which drops their pairing, and install a differently signed app). Never commit it, attach it
to an issue or share it.

### 2. Add the repository secrets

Settings > Secrets and variables > Actions, or with the GitHub CLI:

| Secret                      | Value                                   |
| --------------------------- | --------------------------------------- |
| `ANDROID_KEYSTORE_BASE64`   | the keystore file, base64 encoded       |
| `ANDROID_KEYSTORE_PASSWORD` | the keystore password                   |
| `ANDROID_KEY_ALIAS`         | `sidedeck` (the `-alias` used above)    |
| `ANDROID_KEY_PASSWORD`      | the key password (same as the keystore) |

PowerShell, from the folder that holds the keystore:

```powershell
[Convert]::ToBase64String([IO.File]::ReadAllBytes("$PWD\sidedeck-release.jks")) | gh secret set ANDROID_KEYSTORE_BASE64
gh secret set ANDROID_KEYSTORE_PASSWORD   # prompts for the value
gh secret set ANDROID_KEY_ALIAS
gh secret set ANDROID_KEY_PASSWORD
```

If any of the four is missing, the workflow stops in its first job and nothing is released. An unsigned
APK is never published.

Anyone who can push a `v*` tag can run a workflow that reads these secrets, so restrict tag creation to
maintainers (Settings > Rules > Rulesets, target tags `v*`).

### 3. Create the updater key

The PC app installs only updates signed with this key (minisign). Until the public key is in
`src-tauri/tauri.conf.json` the in-app updater stays off (no requests; the manual check says updates
are not available), and the workflow refuses to release without the key and its secret.

1. Create the pair **outside the repository**. From the repository folder, in PowerShell (it asks for
   a password; pick a strong one):

   ```powershell
   New-Item -ItemType Directory -Force "$HOME\.tauri" | Out-Null
   pnpm tauri signer generate -w "$HOME\.tauri\sidedeck-updater.key"
   ```

   This writes `sidedeck-updater.key` (private) and `sidedeck-updater.key.pub` (public).

2. **Back up the private key and its password** like the Android keystore. If either is lost, installed
   copies can never be updated from the app again (users would have to download the installer by hand).
3. Set the secrets. Neither value appears on screen or in the shell history:

   ```powershell
   cmd /c 'gh secret set TAURI_SIGNING_PRIVATE_KEY < "%USERPROFILE%\.tauri\sidedeck-updater.key"'
   gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD   # prompts for the value
   ```

4. Put the public key in the app: replace `REPLACE_WITH_MINISIGN_PUBLIC_KEY_BEFORE_ENABLING_THE_UPDATER`
   in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`) with the whole content of the `.pub`
   file (one line of base64). Check it with `node scripts/check-update-key.mjs` and commit that change.
   Nothing else is needed to turn the updater on.

Never commit the private key. Changing the public key later cuts off every installed copy: they only
accept the key they were built with.

### How the feed works

The release job builds with `src-tauri/tauri.updater.conf.json`, which turns on the signed updater
artifacts, and uploads `latest.json`. The last job checks that it is signed with the configured key
and copies it to the rolling `updater` release, whose fixed URL the app reads (pre-releases
included, so installed betas and finals are both offered the newest version).

Local builds with `pnpm tauri build --config src-tauri/tauri.release.conf.json` need no key: they make
test installers without updater artifacts.

## Each release

Version numbers follow SemVer; see the branch rules in [CONTRIBUTING.md](../CONTRIBUTING.md).

1. `git switch develop && git pull`, then `git switch -c release/X.Y.Z`.
2. `node scripts/bump-version.mjs X.Y.Z` (also updates the Android `versionCode`), `pnpm version:check`,
   and `git cliff --tag vX.Y.Z -o CHANGELOG.md`.
3. Commit `chore(release): vX.Y.Z`, open a pull request to `master`, wait for CI and merge it with a
   merge commit.
4. Tag that merge commit and push the tag:
   `git switch master && git pull && git tag -a vX.Y.Z -m "SideDeck vX.Y.Z" && git push origin vX.Y.Z`.
5. Watch the `Release` workflow. When it finishes the release is public with
   `SideDeck_X.Y.Z_x64-setup.exe`, `SideDeck-X.Y.Z.apk`, the PawnIO source archives,
   `latest.json`, the installer signature (`.sig`) and `SHA256SUMS.txt`, and the `updater` release
   points at the new version.
6. Merge `master` back into `develop`.

A hotfix is the same from a `hotfix/X.Y.Z` branch created from `master`.

If the workflow fails, the release stays a draft (or does not exist). Fix the cause and re-run the
failed jobs; uploads overwrite existing files. If the fix needs a commit, delete the draft release and
the tag, then tag again.

## Bundled PawnIO

`src-tauri/sensors-ipc/pawnio.pin` holds the version, URL and SHA-256 of the official setup. To
update it, change the three together, take the hash from the file downloaded from the official
release, check its Authenticode publisher (namazso), and update
`src-tauri/windows/licenses/NOTICE.txt` and the PawnIO licence texts if they changed. The release
also attaches the source of the driver (and of the embedded module: keep its tag in `release.yml`
in step with `sensors-service/module/README.md`), as the GPL asks of whoever distributes it.

## Checking a download

`Get-FileHash <file> -Algorithm SHA256` (PowerShell) must match the line in `SHA256SUMS.txt`. The APK
signer can be checked with `apksigner verify --print-certs SideDeck-X.Y.Z.apk`; the certificate digest
must be the same in every release. The installer is not Authenticode-signed, so SmartScreen warns.

## Notes

- A tablet that has a debug build installed must uninstall it first (different signature) and pair again.
- Local release builds are unsigned. To sign one by hand, set `SIDEDECK_KEYSTORE_FILE`,
  `SIDEDECK_KEYSTORE_PASSWORD`, `SIDEDECK_KEY_ALIAS` and `SIDEDECK_KEY_PASSWORD` (all four or none)
  before `./gradlew assembleRelease` in `android/`.
