# Releasing SideDeck

The `Release` workflow (`.github/workflows/release.yml`) runs when a `vX.Y.Z` (or `vX.Y.Z-beta.N`) tag
is pushed. It builds the Windows NSIS installer and the signed Android APK, attaches both and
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

### 3. Updater keys (optional, not used yet)

The in-app updater is not enabled: there is no updater plugin, `tauri.release.conf.json` keeps
`createUpdaterArtifacts` off and the feed step is disabled, so **no minisign key is needed to release**.
When the updater is implemented, generate the pair outside the repository with
`pnpm tauri signer generate -w <path outside the repo>`, back it up like the keystore, put the public
key in `src-tauri/tauri.conf.json` and the private key in the `TAURI_SIGNING_PRIVATE_KEY` secret (the
workflow currently passes an empty password, so a password needs a new secret there).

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
   `SideDeck_X.Y.Z_x64-setup.exe`, `SideDeck-X.Y.Z.apk`, the PawnIO source archives and
   `SHA256SUMS.txt`.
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
