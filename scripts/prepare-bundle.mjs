// Puts what the Windows installer carries besides the app into src-tauri/bundle-extras: the
// sensor service, built in release mode, and the pinned official PawnIO setup. Tauri runs it
// before bundling (`beforeBundleCommand`); `windows/hooks.nsh` picks the files up from there.
//
// SIDEDECK_WITHOUT_PAWNIO=1 builds an installer without PawnIO (offline development only).
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const tauri = fileURLToPath(new URL("../src-tauri/", import.meta.url));
const out = join(tauri, "bundle-extras");
const manifest = join(tauri, "Cargo.toml");
mkdirSync(out, { recursive: true });

const cargo = (args, stdio) =>
  execFileSync("cargo", [...args, "--manifest-path", manifest], { stdio, encoding: "utf8" });

cargo(["build", "--release", "--locked", "-p", "sidedeck-sensors"], "inherit");
const metadata = JSON.parse(
  cargo(["metadata", "--format-version", "1", "--no-deps"], ["ignore", "pipe", "inherit"]),
);
const service = "sidedeck-sensors.exe";
copyFileSync(join(metadata.target_directory, "release", service), join(out, service));

const pin = Object.fromEntries(
  readFileSync(join(tauri, "sensors-ipc", "pawnio.pin"), "utf8")
    .split(/\r?\n/)
    .filter((line) => line.includes("=") && !line.startsWith("#"))
    .map((line) => [line.slice(0, line.indexOf("=")), line.slice(line.indexOf("=") + 1).trim()]),
);
const setup = join(out, "PawnIO_setup.exe");
const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

/** The publisher of the setup, checked where Windows can tell (the pinned hash already decides). */
function checkSigner(path) {
  if (process.platform !== "win32") return;
  const script =
    "$s = Get-AuthenticodeSignature -LiteralPath $env:SIDEDECK_SIGNED_FILE; " +
    '"$($s.Status)`n$($s.SignerCertificate.Subject)"';
  const [status, subject = ""] = execFileSync(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-Command", script],
    {
      encoding: "utf8",
      // A PSModulePath inherited from PowerShell 7 keeps Windows PowerShell from loading
      // the module that has the cmdlet.
      env: { ...process.env, PSModulePath: "", SIDEDECK_SIGNED_FILE: path },
    },
  ).split(/\r?\n/);
  if (status !== "Valid" || !/(^|, )O=namazso(,|$)/.test(subject)) {
    throw new Error(`PawnIO setup: unexpected signature (${status}; ${subject})`);
  }
}

if (process.env.SIDEDECK_WITHOUT_PAWNIO === "1") {
  rmSync(setup, { force: true });
  console.warn("WARNING: building an installer WITHOUT PawnIO");
} else {
  if (!existsSync(setup) || sha256(readFileSync(setup)) !== pin.sha256) {
    const response = await fetch(pin.url);
    if (!response.ok) throw new Error(`PawnIO setup: HTTP ${response.status} from ${pin.url}`);
    const bytes = Buffer.from(await response.arrayBuffer());
    if (sha256(bytes) !== pin.sha256) {
      throw new Error(`PawnIO setup: SHA-256 ${sha256(bytes)} is not the pinned ${pin.sha256}`);
    }
    writeFileSync(setup, bytes);
  }
  checkSigner(setup);
  console.log(`PawnIO ${pin.version} setup verified`);
}
