import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import zlib from "node:zlib";

const root = path.resolve(import.meta.dirname, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "sada صدى package "));
after(() => fs.rmSync(tmp, { recursive: true, force: true }));

function build(app: Buffer, name: string) {
  fs.mkdirSync(path.join(tmp, "release"), { recursive: true });
  fs.writeFileSync(path.join(tmp, "release", "sada-setup.exe"), "setup stub");
  const appExe = path.join(tmp, "sada.exe");
  const outExe = path.join(tmp, name, "Sada-Setup.exe");
  fs.writeFileSync(appExe, app);
  const run = spawnSync(process.execPath, ["installer/scripts/build-setup.mjs", appExe, outExe], {
    cwd: root,
    env: { ...process.env, CARGO_TARGET_DIR: tmp },
    encoding: "utf8",
  });
  return { run, outExe };
}

for (const [name, app] of [
  ["compressible", Buffer.alloc(200_000, "sada ")],
  ["random", randomBytes(50_000)],
] as const) {
  test(`the setup carries the app unchanged (${name})`, () => {
    const { run, outExe } = build(app, name);
    assert.equal(run.status, 0, run.stderr);
    const setup = fs.readFileSync(outExe);
    const trailer = setup.subarray(-24);
    assert.equal(trailer.toString("ascii", 16), "SADASFX1");
    const start = Number(trailer.readBigUInt64LE(0));
    const length = Number(trailer.readBigUInt64LE(8));
    assert.equal(setup.toString("utf8", 0, start), "setup stub");
    assert.equal(start + length + 24, setup.length);

    const zip = setup.subarray(start, start + length);
    const nameEnd = 30 + zip.readUInt16LE(26);
    assert.equal(zip.toString("utf8", 30, nameEnd), "Sada.exe");
    const body = zip.subarray(nameEnd, nameEnd + zip.readUInt32LE(18));
    assert.deepEqual(zip.readUInt16LE(8) === 8 ? zlib.inflateRawSync(body) : body, app);

    const sums = fs.readFileSync(path.join(path.dirname(outExe), "SHA256SUMS.txt"), "ascii");
    assert.equal(sums, `${createHash("sha256").update(setup).digest("hex")}  Sada-Setup.exe\n`);
  });
}

test("every manifest and lock file has the same version", () => {
  const read = (file: string) => fs.readFileSync(path.join(root, file), "utf8");
  const { version } = JSON.parse(read("package.json"));
  for (const file of [
    "package-lock.json",
    "src-tauri/tauri.conf.json",
    "installer/package.json",
    "installer/package-lock.json",
    "installer/src-tauri/tauri.conf.json",
  ]) {
    assert.equal(JSON.parse(read(file)).version, version, file);
  }
  for (const [dir, name] of [["src-tauri", "sada"], ["installer/src-tauri", "sada-setup"]]) {
    const own = `name = "${name}"\nversion = "${version}"`;
    assert.ok(read(`${dir}/Cargo.toml`).replaceAll("\r\n", "\n").includes(own), `${dir}/Cargo.toml`);
    assert.ok(read(`${dir}/Cargo.lock`).replaceAll("\r\n", "\n").includes(own), `${dir}/Cargo.lock`);
  }
});

test("no personal folder is written into the build configuration", () => {
  for (const file of [".cargo/config.toml", "installer/.cargo/config.toml"]) {
    assert.doesNotMatch(fs.readFileSync(path.join(root, file), "utf8"), /[\\/]Users[\\/]|[A-Z]:[\\/]/i, file);
  }
});
