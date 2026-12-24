<div align="center">

<img src="assets/sada-icon.svg" alt="Sada" width="96" height="96" />

# Sada · صدى

**Universal Windows Taskbar Audio & Media Control Hub**
<br>
**محور التحكم الشامل بالصوتيات والوسائط في شريط مهام ويندوز**

<p>
  <a href="#features">Features</a> ·
  <a href="#المميزات">المميزات</a> ·
  <a href="#installation">Installation</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#security">Security</a> ·
  <a href="#credits">Credits</a>
</p>

<p>
  <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%2011%20%2F%2010-07080C?style=flat-square&logo=windows&logoColor=E6B95E">
  <img alt="Stack" src="https://img.shields.io/badge/Tauri%20v2-Rust%20%2B%20React%2019-07080C?style=flat-square&logo=tauri&logoColor=E6B95E">
  <img alt="Bilingual" src="https://img.shields.io/badge/UI-AR%20RTL%20%2B%20EN%20LTR-07080C?style=flat-square">
  <img alt="License" src="https://img.shields.io/badge/license-MIT-07080C?style=flat-square">
</p>

</div>

---

## Features

**Sada (`صدى`)** is a lightweight, native Windows audio and media control hub that lives cleanly inside your Windows Taskbar. It works universally across **all** audio and media sources — browsers (YouTube, Chrome, Edge, Firefox, Zen), podcasts, lectures, voice calls, games, and desktop players.

- **Inline Clear Glass Taskbar Widget**: Transparent resting appearance that blends into the Windows taskbar, turning on hover into a dark glass capsule with Play/Pause, Previous/Next, the active media title, live 4-bar WASAPI audio level meter, and mouse-wheel master volume control. Readable on dark and light taskbars.
- **RTL & LTR Taskbar + Per-Monitor DPI Aware**: Automatically detects `Shell_TrayWnd` and `TrayNotifyWnd` in true physical pixels (`PerMonitorV2`) for both Arabic RTL and English LTR Windows layouts. Drag horizontally anywhere along the taskbar (position saved automatically) or double-click to reset. The widget needs a horizontal taskbar; on a vertical one, use the tray icon and the hotkeys.
- **Universal Media Flyout (All SMTC Sessions)**: Opaque `#07080C` dark shell with native Windows 11 rounded corners (`DWMWCP_ROUND`), closes as soon as you click outside it, artwork thumbnail, scrubbable timeline, and quick source switcher pills when multiple apps are playing.
- **WASAPI Per-App Volume Mixer**: Adjust volume or mute any active Windows audio application individually (browsers, Discord, games, desktop players, System Sounds).
- **1-Click Audio Output Switcher**: Switch default playback endpoints (Headphones, Speakers, HDMI monitors) directly from the flyout.
- **Bilingual & Themeable**: Full Arabic (RTL) and English (LTR) interface with offline bundled `IBM Plex Sans Arabic` and `Plus Jakarta Sans`, `tabular-nums` alignment, 3 accent themes (Obsidian Gold, Arctic Slate, Emerald Studio), global media/mute hotkeys, and Launch on Startup.

---

## المميزات

**صدى (`Sada`)** هو محور تحكم خفيف وسريع بالصوتيات والوسائط يندمج مباشرة داخل شريط مهام ويندوز، ويعمل مع **جميع** مصادر الصوت والتشغيل: المتصفحات (يوتيوب، كروم، إيدج، فايرفوكس)، البودكاست، المحاضرات، المكالمات، الألعاب، ومشغّلات الوسائط.

- **وحدة شريط مهام شفافة (Clear Glass)**: مظهر هادئ يندمج مع شريط المهام مع تحكم مباشر بالتشغيل/الإيقاف، السابق/التالي، مؤشر نبض صوتي حي، والتحكم بمستوى الصوت عبر عجلة الفأرة.
- **دعم كامل للغة العربية (RTL) والإنجليزية (LTR)**: اكتشاف تلقائي لجهة شريط المهام بدقة البكسل الفيزيائي (`PerMonitorV2`) مع إمكانية السحب الأفقي والنقر المزدوج لإعادة الضبط. تحتاج الأداة إلى شريط مهام أفقي.
- **نافذة تحكم شاملة (Flyout)**: استعراض جميع جلسات الوسائط النشطة (SMTC)، شريط تمرير تفاعلي، مازج صوت لكل تطبيق على حدة (WASAPI)، ومبدّل أجهزة الإخراج بنقرة واحدة.
- **مثبّت مظلم مخصص (`Sada-Setup.exe`)**: مثبّت ذاتي الاستخراج (SFX) سريع بدون NSIS، يحافظ على إعداداتك عند الترقية، ومعه أداة إزالة.

---

## Installation

1. Download **`Sada-Setup.exe`** and **`SHA256SUMS.txt`** from the release output.
2. Verify the SHA-256 checksum in PowerShell:
   ```powershell
   Get-FileHash .\Sada-Setup.exe -Algorithm SHA256
   Get-Content .\SHA256SUMS.txt
   ```
3. Run **`Sada-Setup.exe`** (supports fresh install and Express Upgrade into `%LOCALAPPDATA%\Programs\Sada`).

Removing Sada from Windows Settings deletes the app, its shortcuts and its cache. Your settings stay in `%APPDATA%\Sada`; delete that folder too if you do not plan to come back.

### Building from Source

```powershell
# Prerequisites: Node.js 22.18+, Rust (MSVC), WebView2
npm ci
npm ci --prefix installer

npm test         # frontend, app and installer tests
npm run release  # release-out/Sada-Setup.exe and SHA256SUMS.txt
```

The tests need no audio device or player, and do not change volume or playback.

---

## Architecture

```mermaid
flowchart LR
    SMTC["Windows SMTC<br/>(All Media Sessions)"] --> Core["Sada Rust Core<br/>(Tauri v2 + Win32)"]
    WASAPI["WASAPI + IPolicyConfig<br/>(Per-App Mixer & Devices)"] --> Core
    Core --> Bar["Inline Taskbar Widget<br/>(Clear Glass · PerMonitorV2)"]
    Core --> Flyout["Opaque Audio Flyout<br/>(#07080C · DWMWCP_ROUND)"]
```

---

## Security

- **Strict CSP & Least-Privilege Capabilities**: WebView2 runs with `default-src 'self'`, and the flyout page may only listen for state events and call Sada's own commands (`src-tauri/capabilities/default.json`).
- **Zero Command Injection**: All SMTC, WASAPI, and output device switching calls execute directly via typed Windows COM/WinRT APIs — no shell spawning.
- **Hardened Release Binaries**: Built with Control Flow Guard (`/guard:cf`), ASLR/High-Entropy VA, DEP/NX, and stripped debug symbols. `npm run release` replaces the paths of the build PC and stops if the home folder is still visible in the result.
- **No Network**: Sada makes no network requests of its own: no account, telemetry or update check. What you play stays on your PC.

---

## Credits

The idea comes from [Taskbar Music Lounge](https://github.com/ramensoftware/windhawk-mods/blob/main/mods/taskbar-music-lounge.wh.cpp), a Windhawk mod by Hashah2311. This repository began as a modified version of it before Sada was written in Rust.
