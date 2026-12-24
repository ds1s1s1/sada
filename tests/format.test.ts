import assert from "node:assert/strict";
import { test } from "node:test";
import { formatMs, shortcutFromKeys } from "../src/format.ts";

const press = (code: string, mods = "") => ({
  code,
  ctrlKey: mods.includes("c"),
  altKey: mods.includes("a"),
  shiftKey: mods.includes("s"),
});

test("times read as minutes, and as hours for long recordings", () => {
  assert.equal(formatMs(0), "0:00");
  assert.equal(formatMs(83_999), "1:23");
  assert.equal(formatMs(3_599_000), "59:59");
  assert.equal(formatMs(7_503_000), "2:05:03");
  assert.equal(formatMs(-5_000), "0:00");
});

test("shortcuts are written the way the backend reads them", () => {
  assert.equal(shortcutFromKeys(press("Space", "ca")), "Ctrl+Alt+Space");
  assert.equal(shortcutFromKeys(press("KeyM", "cas")), "Ctrl+Alt+Shift+M");
  assert.equal(shortcutFromKeys(press("Digit7", "a")), "Alt+7");
  assert.equal(shortcutFromKeys(press("ArrowLeft", "c")), "Ctrl+Left");
  assert.equal(shortcutFromKeys(press("F9", "s")), "Shift+F9");
});

test("shortcuts that would block normal typing are refused", () => {
  assert.equal(shortcutFromKeys(press("KeyA")), null);
  assert.equal(shortcutFromKeys(press("KeyA", "s")), null);
  assert.equal(shortcutFromKeys(press("Space", "s")), null);
  assert.equal(shortcutFromKeys(press("F5")), null);
});

test("modifier keys alone do not end the recording", () => {
  for (const code of ["ControlLeft", "AltRight", "ShiftLeft", "MetaLeft", "Tab", ""]) {
    assert.equal(shortcutFromKeys(press(code, "ca")), null, code);
  }
});
