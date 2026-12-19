import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const release = process.argv.includes("--release");
const windows = process.platform === "win32";
const builds = windows
  ? [
      {
        targetDir: fileURLToPath(new URL("../src-tauri/overlay-dx/target", import.meta.url)),
        manifest: "src-tauri/overlay-dx/Cargo.toml",
      },
    ]
  : [
      {
        targetDir: fileURLToPath(new URL("../src-tauri/overlay-layer/target", import.meta.url)),
        manifest: "src-tauri/overlay-layer/Cargo.toml",
      },
      {
        targetDir: fileURLToPath(new URL("../src-tauri/overlay-gl/target", import.meta.url)),
        manifest: "src-tauri/overlay-gl/Cargo.toml",
      },
    ];

for (const build of builds) {
  const args = ["build", "--target-dir", build.targetDir];
  if (release) args.push("--release");
  args.push("--manifest-path", build.manifest);
  const result = spawnSync("cargo", args, { stdio: "inherit" });
  if (result.status !== 0) process.exit(result.status ?? 1);
}
