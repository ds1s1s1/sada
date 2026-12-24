// Builds release-out/Sada-Setup.exe: the app, the setup around it, and SHA256SUMS.txt.
import { execSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const out = path.join(root, "release-out");
fs.mkdirSync(out, { recursive: true });

// Rust puts source paths into the exe files. Without this they would show the user name.
const remap = [
  [os.homedir(), "/user"],
  [root, "/sada"],
].flatMap(([from, to]) => [from, from.replaceAll("\\", "/")].map((p) => `--remap-path-prefix=${p}=${to}`));
fs.writeFileSync(
  path.join(out, "remap.toml"),
  `[target.x86_64-pc-windows-msvc]\nrustflags = ${JSON.stringify(remap)}\n`,
);

const run = (command, cwd) => execSync(command, { cwd, stdio: "inherit" });
run("npx tauri build --no-bundle -- --config ../release-out/remap.toml", root);
run("npx tauri build --no-bundle -- --config ../../release-out/remap.toml", path.join(root, "installer"));

const target = process.env.CARGO_TARGET_DIR ?? path.join(root, "src-tauri", "target");
const exe = path.join(target, "release", "sada.exe");
run(`node installer/scripts/build-setup.mjs "${exe}" release-out/Sada-Setup.exe`, root);

fs.rmSync(path.join(out, "remap.toml"));
const leaked = ["Sada-Setup.exe", exe].filter((file) => {
  const bytes = fs.readFileSync(path.resolve(out, file));
  return bytes.includes(os.homedir()) || bytes.includes(os.homedir().replaceAll("\\", "/"));
});
if (leaked.length > 0) {
  console.error("[release] The home folder is still visible in:", leaked);
  process.exit(1);
}
