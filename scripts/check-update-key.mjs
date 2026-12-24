// Release guard for the in-app updater.
//
//   node scripts/check-update-key.mjs                    the configured public key is a real one
//   node scripts/check-update-key.mjs feed/latest.json   and the feed was signed with its pair
//
// An installed app refuses anything else, so publishing it would strand every user.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

/**
 * The key id inside a minisign public key or signature as Tauri stores them: base64 of the text
 * file, whose second line is the algorithm (2 bytes), the key id (8) and the key or signature.
 */
export function keyId(encoded, length) {
  const line = Buffer.from(encoded.trim(), "base64").toString("utf8").split(/\r?\n/)[1] ?? "";
  const bytes = Buffer.from(line.trim(), "base64");
  if (bytes.length !== length || bytes[0] !== 0x45) return null;
  return bytes.subarray(2, 10).toString("hex");
}

/** A public key is 42 bytes, a signature 74. */
export const publicKeyId = (encoded) => keyId(encoded, 42);
export const signatureKeyId = (encoded) => keyId(encoded, 74);

/** The reasons not to release; empty when everything matches. */
export function problems(pubkey, feed) {
  const expected = publicKeyId(pubkey ?? "");
  if (!expected) {
    return ["src-tauri/tauri.conf.json has no real updater public key. See docs/releasing.md."];
  }
  if (!feed) return [];
  const platforms = Object.entries(feed.platforms ?? {});
  if (platforms.length === 0) return ["latest.json lists no platform."];
  return platforms
    .filter(([, entry]) => signatureKeyId(entry.signature ?? "") !== expected)
    .map(([name]) => `latest.json: ${name} is not signed with the configured key.`);
}

function main(feedPath) {
  const config = JSON.parse(
    readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"),
  );
  const feed = feedPath ? JSON.parse(readFileSync(feedPath, "utf8")) : undefined;
  const found = problems(config.plugins?.updater?.pubkey, feed);
  for (const problem of found) console.error(`::error::${problem}`);
  process.exitCode = found.length === 0 ? 0 : 1;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv[2]);
}
