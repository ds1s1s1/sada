<div align="center">

[English](README.md) &middot; **العربية**

<br />

<img src="assets/sada-icon.svg" alt="صدى" width="96" height="96" />

# صدى (Sada)

**محور التحكم الشامل بالصوتيات والوسائط في شريط مهام ويندوز**

<p>
  <a href="#المميزات">المميزات</a> ·
  <a href="#التثبيت">التثبيت</a> ·
  <a href="#البنية">البنية</a> ·
  <a href="#الأمان">الأمان</a> ·
  <a href="#الشكر-والتقدير">الشكر والتقدير</a>
</p>

<p>
  <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%2011%20%2F%2010-07080C?style=flat-square&logo=windows&logoColor=E6B95E">
  <img alt="Stack" src="https://img.shields.io/badge/Tauri%20v2-Rust%20%2B%20React%2019-07080C?style=flat-square&logo=tauri&logoColor=E6B95E">
  <img alt="Bilingual" src="https://img.shields.io/badge/UI-AR%20RTL%20%2B%20EN%20LTR-07080C?style=flat-square">
  <img alt="License" src="https://img.shields.io/badge/license-MIT-07080C?style=flat-square">
</p>

</div>

---

<div dir="rtl">

## المميزات

**صدى (`Sada`)** هو محور تحكم خفيف وسريع بالصوتيات والوسائط يندمج مباشرة داخل شريط مهام ويندوز، ويعمل مع **جميع** مصادر الصوت والتشغيل: المتصفحات (YouTube وChrome وEdge وFirefox وZen)، البودكاست، المحاضرات، المكالمات، الألعاب، ومشغّلات الوسائط.

- **وحدة شريط مهام شفافة (Clear Glass)**: مظهر شفاف يندمج مع شريط المهام ويتحول عند التمرير إلى كبسولة زجاجية داكنة فيها التشغيل/الإيقاف، السابق/التالي، عنوان الوسائط، مؤشر نبض صوتي حي (4 أشرطة WASAPI)، والتحكم بمستوى الصوت الرئيسي بعجلة الفأرة. واضح على الشريط الداكن والفاتح.
- **دعم كامل لـ RTL وLTR ودقة الشاشات (`PerMonitorV2`)**: يكتشف `Shell_TrayWnd` و`TrayNotifyWnd` بالبكسل الفعلي لنظامي ويندوز العربي والإنجليزي. يمكنك السحب أفقيًا لأي موضع (مع الحفظ التلقائي) أو الضغط المزدوج لإعادة الضبط. تحتاج الأداة إلى شريط مهام أفقي، وعلى الشريط العمودي استخدم أيقونة الصينية والاختصارات.
- **نافذة تحكم شاملة (Flyout)**: واجهة داكنة `#07080C` بزوايا ويندوز 11 الدائرية (`DWMWCP_ROUND`) تُغلق فور الضغط خارجها، وتعرض جميع جلسات الوسائط النشطة (SMTC)، صورة الغلاف، شريط تمرير تفاعلي، ومبدّل سريع عند تشغيل أكثر من مصدر.
- **مازج صوت لكل تطبيق (WASAPI)**: تحكم بمستوى الصوت أو اكتم كل تطبيق صوتي نشط على حدة (المتصفحات، Discord، الألعاب، مشغّلات الوسائط، أصوات النظام).
- **مبدّل أجهزة الإخراج بنقرة واحدة**: بدّل بين السماعات ومكبرات الصوت وشاشات HDMI مباشرةً من النافذة.
- **ثنائي اللغة وقابل للتخصيص**: واجهة عربية (RTL) وإنجليزية (LTR) مع خطي `IBM Plex Sans Arabic` و`Plus Jakarta Sans` مدمجين أوفلاين، و3 سمات (Obsidian Gold وArctic Slate وEmerald Studio)، واختصارات عامة، وخيار التشغيل مع بدء النظام.

---

## التثبيت

1. نزّل **`Sada-Setup.exe`** و**`SHA256SUMS.txt`** من صفحة الإصدار.
2. تحقق من بصمة SHA-256 عبر PowerShell:

</div>

```powershell
Get-FileHash .\Sada-Setup.exe -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

<div dir="rtl">

3. شغّل **`Sada-Setup.exe`** (يدعم التثبيت الجديد والترقية السريعة إلى `%LOCALAPPDATA%\Programs\Sada`).

حذف Sada من إعدادات ويندوز يزيل التطبيق واختصاراته وملفات التخزين المؤقت، بينما تبقى إعداداتك في `%APPDATA%\Sada` (احذفه إن لم تعد بحاجة لها).

### البناء من المصدر

</div>

```powershell
# Prerequisites: Node.js 22.18+, Rust (MSVC), WebView2
npm ci
npm ci --prefix installer

npm test         # frontend, app and installer tests
npm run release  # release-out/Sada-Setup.exe and SHA256SUMS.txt
```

<div dir="rtl">

لا تحتاج الاختبارات إلى جهاز صوت أو مشغّل، ولا تغيّر مستوى الصوت أو التشغيل.

---

## البنية

</div>

```mermaid
flowchart LR
    SMTC["Windows SMTC<br/>(All Media Sessions)"] --> Core["Sada Rust Core<br/>(Tauri v2 + Win32)"]
    WASAPI["WASAPI + IPolicyConfig<br/>(Per-App Mixer & Devices)"] --> Core
    Core --> Bar["Inline Taskbar Widget<br/>(Clear Glass · PerMonitorV2)"]
    Core --> Flyout["Opaque Audio Flyout<br/>(#07080C · DWMWCP_ROUND)"]
```

---

<div dir="rtl">

## الأمان

- **سياسة CSP صارمة وأقل صلاحيات ممكنة**: يعمل WebView2 بـ `default-src 'self'` وتقتصر صلاحيات النافذة على أحداث الحالة وأوامر Sada فقط (`src-tauri/capabilities/default.json`).
- **بدون حقن أوامر**: كل استدعاءات SMTC وWASAPI وتبديل أجهزة الإخراج تتم عبر واجهات Windows COM/WinRT مباشرة بدون تشغيل أي صدفة (shell).
- **ملفات تنفيذية محصّنة**: مبنية مع Control Flow Guard (`/guard:cf`) وASLR/High-Entropy VA وDEP/NX وإزالة رموز التنقيح. يستبدل `npm run release` مسارات جهاز البناء ويتوقف إذا ظهر مجلد المستخدم في الناتج.
- **بدون شبكة**: لا يرسل Sada أي طلبات شبكة من تلقاء نفسه — لا حساب، ولا تتبع، ولا فحص تحديثات. كل ما تشغّله يبقى على جهازك.

---

## الشكر والتقدير

الفكرة مستوحاة من [Taskbar Music Lounge](https://github.com/ramensoftware/windhawk-mods/blob/main/mods/taskbar-music-lounge.wh.cpp)، وهو تعديل Windhawk للمطور Hashah2311. بدأ هذا المستودع كنسخة معدّلة منه قبل إعادة كتابة Sada بلغة Rust.

</div>
