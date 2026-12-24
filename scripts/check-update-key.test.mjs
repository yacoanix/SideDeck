import { describe, expect, it } from "vitest";
import { problems, publicKeyId } from "./check-update-key.mjs";

// The public key of the minisign documentation, wrapped as Tauri configures it.
const wrap = (line) => Buffer.from(`untrusted comment: test\n${line}\n`).toString("base64");
const published = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
const pubkey = wrap(published);

// Not a signature of anything: only the layout and the key id matter to the guard.
const signature = (keyIdFrom) => {
  const bytes = Buffer.alloc(74);
  bytes.write("ED");
  Buffer.from(keyIdFrom, "base64").copy(bytes, 2, 2, 10);
  return wrap(bytes.toString("base64"));
};
const feed = (value) => ({ platforms: { "windows-x86_64": { signature: value } } });

describe("updater key guard", () => {
  it("refuses the placeholder", () => {
    const placeholder = "REPLACE_WITH_MINISIGN_PUBLIC_KEY_BEFORE_ENABLING_THE_UPDATER";
    expect(publicKeyId(placeholder)).toBeNull();
    expect(problems(placeholder)).toHaveLength(1);
    expect(problems(undefined)).toHaveLength(1);
    expect(problems(pubkey)).toEqual([]);
  });

  it("requires the feed to be signed with the configured key", () => {
    expect(problems(pubkey, feed(signature(published)))).toEqual([]);
    const other = Buffer.alloc(42, 7).toString("base64");
    expect(problems(pubkey, feed(signature(other)))).toHaveLength(1);
    expect(problems(pubkey, feed(""))).toHaveLength(1);
    expect(problems(pubkey, { platforms: {} })).toHaveLength(1);
  });
});
