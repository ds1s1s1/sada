import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer, type ViteDevServer } from "vite";
import { getCopy } from "../src/i18n.ts";
import type { AppSettings, MediaSessionInfo, UiSnapshot } from "../src/types.ts";

let vite: ViteDevServer;
let render: (snapshot: UiSnapshot) => string;

before(async () => {
  vite = await createServer({
    server: { middlewareMode: true, ws: false },
    appType: "custom",
    logLevel: "error",
  });
  const { Flyout } = await vite.ssrLoadModule("/src/components/Flyout.tsx");
  render = (snapshot) => renderToStaticMarkup(createElement(Flyout, { snapshot }));
});
after(() => vite.close());

function snapshot(session: Partial<MediaSessionInfo> | null, settings: Partial<AppSettings> = {}): UiSnapshot {
  const media: MediaSessionInfo = {
    app_id: "player.exe",
    app_name: "Player",
    accent_hex: "#112233",
    title: "Song",
    subtitle: "Artist",
    album: "",
    is_playing: true,
    status: "playing",
    can_play_pause: true,
    can_next: true,
    can_previous: true,
    can_seek: true,
    position_ms: 83_000,
    duration_ms: 7_503_000,
    artwork_id: null,
    ...session,
  };
  return {
    settings: {
      language: "en",
      theme: "obsidian",
      show_taskbar_bar: true,
      bar_offset_x: null,
      hide_in_fullscreen: true,
      preferred_app: null,
      hotkey_play_pause: "Ctrl+Alt+Space",
      hotkey_mute: "Ctrl+Alt+M",
      launch_on_startup: false,
      ...settings,
    },
    sessions: session ? [media] : [],
    active_app_id: session ? media.app_id : null,
    audio: {
      master_volume: 0.42,
      master_muted: false,
      master_peak: 0,
      devices: [{ id: "a", name: "Speakers", is_default: true }],
      app_sessions: [],
    },
    hotkey_errors: { play_pause: false, mute: false },
  };
}

/** Opening tag of the control with this label. */
function tag(html: string, label: string): string {
  const found = html.match(new RegExp(`<(?:button|input)[^>]*aria-label="${label}"[^>]*>`));
  assert.ok(found, `no control named ${label}`);
  return found[0];
}

test("both languages have the same texts and none is empty", () => {
  const en = getCopy("en");
  const ar = getCopy("ar");
  assert.deepEqual(Object.keys(ar).sort(), Object.keys(en).sort());
  for (const [key, value] of Object.entries(ar)) {
    for (const text of typeof value === "string" ? [value] : Object.values(value)) {
      assert.match(text as string, /[\u0600-\u06FF]/, `${key} is not translated`);
    }
  }
});

test("shows the playing track with its times", () => {
  const html = render(snapshot({}));
  for (const text of ["Song", "Artist", "1:23", "2:05:03", "42%"]) assert.ok(html.includes(text), text);
  tag(html, "Pause");
});

test("buttons the player does not support are disabled", () => {
  const html = render(snapshot({ can_next: false, is_playing: false, can_seek: false }));
  assert.match(tag(html, "Next"), / disabled=""/);
  assert.doesNotMatch(tag(html, "Previous"), / disabled=""/);
  assert.doesNotMatch(tag(html, "Play"), / disabled=""/);
  assert.match(tag(html, "Playback position"), / disabled=""/);
});

test("Arabic mirrors the page but not the player controls", () => {
  const html = render(snapshot({}, { language: "ar" }));
  assert.match(html, /^<div dir="rtl"/);
  for (const label of ["السابق", "موضع التشغيل"]) {
    const before = html.slice(0, html.indexOf(tag(html, label)));
    assert.match(before.slice(before.lastIndexOf("<div")), /^<div dir="ltr"/, label);
  }
});

test("without media there is a hint and no transport buttons", () => {
  const html = render(snapshot(null));
  assert.ok(html.includes(getCopy("en").noActiveMedia));
  assert.ok(!html.includes('aria-label="Next"'));
});

test("without an output device the volume slider is disabled", () => {
  const snap = snapshot({});
  assert.doesNotMatch(tag(render(snap), "Master Volume"), / disabled=""/);
  snap.audio.devices = [];
  assert.match(tag(render(snap), "Master Volume"), / disabled=""/);
});

test("titles from web pages are shown as text", () => {
  const html = render(snapshot({ title: '<img src=x onerror="alert(1)">' }));
  assert.ok(!html.includes("<img src=x"));
  assert.ok(html.includes("&lt;img src=x"));
});

test("two sessions of one app are both listed", () => {
  const snap = snapshot({ title: "One" });
  snap.sessions.push({ ...snap.sessions[0], title: "Two" });
  assert.equal(render(snap).split("max-w-[96px]").length - 1, 2);
});
