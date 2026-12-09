// Builds the `pvpn` CLI and copies it to apps/desktop/src-tauri/binaries
// under the target-triple name Tauri expects for sidecars.
//
//   node scripts/prepare-sidecar.mjs [--release] [--target <triple>]
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, chmodSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const release = args.includes("--release");
const ti = args.indexOf("--target");
const host = execFileSync("rustc", ["-vV"], { encoding: "utf8" }).match(/^host: (.+)$/m)[1];
const target = ti >= 0 ? args[ti + 1] : process.env.TAURI_ENV_TARGET_TRIPLE || host;

const cargoArgs = ["build", "-p", "pvpn-cli", "--locked"];
if (release) cargoArgs.push("--release");
if (target !== host) cargoArgs.push("--target", target);
execFileSync("cargo", cargoArgs, { cwd: root, stdio: "inherit" });

const targetDir = process.env.CARGO_TARGET_DIR || join(root, "target");
const ext = target.includes("windows") ? ".exe" : "";
const built = join(targetDir, ...(target !== host ? [target] : []), release ? "release" : "debug", `pvpn${ext}`);
const out = join(root, "apps/desktop/src-tauri/binaries", `pvpn-${target}${ext}`);
mkdirSync(dirname(out), { recursive: true });
copyFileSync(built, out);
if (!ext) chmodSync(out, 0o755);
console.log(`sidecar: ${out}`);
