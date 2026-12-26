# Contributing to SideDeck

Thanks for your interest! Please read this before opening a pull request.

## Contributor License Agreement

SideDeck is licensed under the [GPL-3.0](LICENSE). Before your first pull request can be merged, you need to sign the [Contributor License Agreement](CLA.md). A bot will ask you on the pull request; you sign once by replying with a comment, and it covers all your future contributions. You keep the copyright to your work; the CLA lets the maintainer keep distributing SideDeck under the GPL and, if needed, under other licenses too.

## Branch model

| Branch                   | Purpose                                                   |
| ------------------------ | --------------------------------------------------------- |
| `master`                 | Stable. Only release/hotfix merges, each tagged `vX.Y.Z`. |
| `develop`                | Integration branch. **Open your PRs against `develop`.**  |
| `feature/<scope>-<desc>` | New features, branched from `develop`.                    |
| `fix/<scope>-<desc>`     | Bug fixes, branched from `develop`.                       |
| `release/X.Y.Z`          | Release preparation (version bump + changelog).           |
| `hotfix/X.Y.Z`           | Urgent fixes branched from `master`.                      |

Feature and fix PRs are **squash-merged**, so the PR title must follow the commit convention below.

## Commit convention

[Conventional Commits](https://www.conventionalcommits.org/), in English:

```
type(scope): short imperative summary

Optional body explaining what and why.

Optional footers (BREAKING CHANGE: ..., Closes #123)
```

- **types**: `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`, `revert`
- **scopes**: see `commitlint.config.js`

## Versioning

[SemVer](https://semver.org/). Before 1.0.0, `feat` bumps the minor version and `fix`/`perf` the patch version. The changelog is generated from commits with [git-cliff](https://git-cliff.org/).

## Checks

Before pushing, make sure these pass:

```bash
cd src-tauri && cargo fmt --check && cargo clippy -- -D warnings && cargo test
pnpm lint && pnpm check && pnpm test && pnpm version:check
```

Device tests on a tablet: see [docs/device-testing.md](docs/device-testing.md).

## Releasing (maintainers)

1. `git switch develop && git pull`, then `git switch -c release/X.Y.Z`.
2. `node scripts/bump-version.mjs X.Y.Z` and `git cliff --tag vX.Y.Z -o CHANGELOG.md`.
3. Commit `chore(release): vX.Y.Z`, open a PR to `master` and merge it with a merge commit.
4. Tag `master`: `git tag -a vX.Y.Z -m "SideDeck vX.Y.Z" && git push origin vX.Y.Z`.
5. The `Release` workflow builds the Windows NSIS installer and the signed Android APK and publishes the GitHub release with SHA-256 checksums and notes from git-cliff. One-time setup and details: [docs/releasing.md](docs/releasing.md).
6. Merge `master` back into `develop`.

## Security-sensitive changes

SideDeck executes things on your PC on behalf of a connected device. Anything touching the server,
pairing, actions or the Tauri capabilities must keep the principles in [SECURITY.md](SECURITY.md)
(the device can only press predefined buttons; no commands, paths or arguments from the device).
