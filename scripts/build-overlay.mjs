import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const release = process.argv.includes("--release");
const targetDir = fileURLToPath(new URL("../src-tauri/overlay-layer/target", import.meta.url));
const args = ["build", "--target-dir", targetDir];
if (release) args.push("--release");
args.push("--manifest-path", "src-tauri/overlay-layer/Cargo.toml");
const result = spawnSync("cargo", args, { stdio: "inherit" });
process.exit(result.status ?? 1);
