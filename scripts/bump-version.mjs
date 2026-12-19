#!/usr/bin/env node
// Usage: node scripts/bump-version.mjs [<version>]
// With a version: updates package.json, src-tauri/Cargo.toml, src-tauri/tauri.conf.json and
// android/app/build.gradle.kts (versionName + versionCode).
// Without: prints current versions and exits non-zero if they differ.
//
// Android versionCode formula (deterministic, monotonic for SemVer ordering):
//   versionCode = major * 1_000_000 + minor * 10_000 + patch * 100 + pre
// where `pre` is the numeric part of a `-beta.N` / `-rc.N` / `-alpha.N` suffix (N, max 98),
// and 99 for a final release (so 1.0.0 > 1.0.0-rc.5). Without a suffix pre = 99.
// Limits: minor <= 99, patch <= 99, pre <= 98. 0.1.0-beta.1 -> 10001.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const files = {
  "package.json": join(root, "package.json"),
  "src-tauri/Cargo.toml": join(root, "src-tauri", "Cargo.toml"),
  "src-tauri/tauri.conf.json": join(root, "src-tauri", "tauri.conf.json"),
  "android/app/build.gradle.kts": join(root, "android", "app", "build.gradle.kts"),
};

const SEMVER =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$/;

// Matches `version = "x"` only inside the [package] table.
const CARGO_PACKAGE_VERSION = /(\[package\][^[]*?\r?\n\s*version\s*=\s*")([^"]*)(")/;
const JSON_VERSION = /^(\s*"version"\s*:\s*")([^"]*)(")/m;
const GRADLE_VERSION_NAME = /^(\s*versionName\s*=\s*")([^"]*)(")/m;
const GRADLE_VERSION_CODE = /^(\s*versionCode\s*=\s*)(\d+)/m;

const patterns = {
  "package.json": JSON_VERSION,
  "src-tauri/Cargo.toml": CARGO_PACKAGE_VERSION,
  "src-tauri/tauri.conf.json": JSON_VERSION,
  "android/app/build.gradle.kts": GRADLE_VERSION_NAME,
};

function readVersion(name) {
  const match = readFileSync(files[name], "utf8").match(patterns[name]);
  if (!match) throw new Error(`Could not find a version in ${name}`);
  return match[2];
}

export function versionCode(version) {
  const m = SEMVER.exec(version);
  if (!m) throw new Error(`Invalid semver version: ${version}`);
  const [major, minor, patch] = [Number(m[1]), Number(m[2]), Number(m[3])];
  let pre = 99;
  if (m[4] !== undefined) {
    const n = /(\d+)$/.exec(m[4]);
    pre = n ? Number(n[1]) : 0;
  }
  if (minor > 99 || patch > 99 || pre > 98 + (m[4] === undefined ? 1 : 0)) {
    throw new Error(`Version ${version} exceeds the versionCode formula limits`);
  }
  return major * 1_000_000 + minor * 10_000 + patch * 100 + pre;
}

function main() {
  const next = process.argv[2];

  if (next === undefined) {
    const versions = Object.keys(files).map((name) => [name, readVersion(name)]);
    for (const [name, version] of versions) console.log(`${name}: ${version}`);
    const gradle = readFileSync(files["android/app/build.gradle.kts"], "utf8");
    const code = gradle.match(GRADLE_VERSION_CODE);
    const expected = String(versionCode(versions[0][1]));
    if (!code || code[2] !== expected) {
      console.error(`android versionCode is ${code?.[2]}, expected ${expected}.`);
      process.exit(1);
    }
    console.log(`android/app/build.gradle.kts versionCode: ${code[2]}`);
    if (new Set(versions.map(([, v]) => v)).size !== 1) {
      console.error("Version mismatch between files.");
      process.exit(1);
    }
  } else {
    if (!SEMVER.test(next)) {
      console.error(`Invalid semver version: ${next}`);
      process.exit(1);
    }
    const code = versionCode(next);
    for (const name of Object.keys(files)) {
      let content = readFileSync(files[name], "utf8");
      content = content.replace(patterns[name], `$1${next}$3`);
      if (name === "android/app/build.gradle.kts") {
        content = content.replace(GRADLE_VERSION_CODE, `$1${code}`);
      }
      writeFileSync(files[name], content);
      console.log(`${name}: ${next}`);
    }
    console.log(`android versionCode: ${code}`);
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
