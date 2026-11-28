import type { Language, ThemeId } from "./types";

export interface Copy {
  appName: string;
  tagline: string;
  ready: string;
  tabMedia: string;
  tabMixer: string;
  tabSettings: string;
  noActiveMedia: string;
  noActiveMediaHint: string;
  sources: string;
  autoSource: string;
  masterOutput: string;
  outputDevice: string;
  appMixer: string;
  noAudioApps: string;
  muted: string;
  mute: string;
  unmute: string;
  play: string;
  pause: string;
  previous: string;
  next: string;
  settingsTitle: string;
  languageLabel: string;
  themeLabel: string;
  themes: Record<ThemeId, string>;
  taskbarWidgetLabel: string;
  resetWidgetPos: string;
  hideFullscreenLabel: string;
  launchStartupLabel: string;
  hotkeyPlayPause: string;
  hotkeyMute: string;
  pressShortcut: string;
  closeLabel: string;
}

const EN: Copy = {
  appName: "Sada",
  tagline: "Taskbar Audio & Media Hub",
  ready: "Sada · Ready",
  tabMedia: "Playback",
  tabMixer: "Mixer",
  tabSettings: "Settings",
  noActiveMedia: "No active media session",
  noActiveMediaHint: "Start playback in any browser, player, or app to control it here.",
  sources: "Sources",
  autoSource: "Auto",
  masterOutput: "Master Volume",
  outputDevice: "Output Device",
  appMixer: "Per-App Volume",
  noAudioApps: "No active audio streams",
  muted: "Muted",
  mute: "Mute",
  unmute: "Unmute",
  play: "Play",
  pause: "Pause",
  previous: "Previous",
  next: "Next",
  settingsTitle: "Preferences",
  languageLabel: "Language",
  themeLabel: "Accent Theme",
  themes: {
    obsidian: "Obsidian Gold",
    slate: "Arctic Slate",
    emerald: "Emerald Studio",
  },
  taskbarWidgetLabel: "Show Taskbar Widget",
  resetWidgetPos: "Reset Position",
  hideFullscreenLabel: "Hide in Fullscreen",
  launchStartupLabel: "Launch on Startup",
  hotkeyPlayPause: "Play / Pause Hotkey",
  hotkeyMute: "Master Mute Hotkey",
  pressShortcut: "Press keys...",
  closeLabel: "Close",
};

const AR: Copy = {
  appName: "صدى",
  tagline: "محور التحكم بالصوتيات والوسائط",
  ready: "صدى · جاهز",
  tabMedia: "التشغيل",
  tabMixer: "المازج",
  tabSettings: "الإعدادات",
  noActiveMedia: "لا توجد جلسة وسائط نشطة",
  noActiveMediaHint: "شغّل أي مقطع في المتصفح أو المشغّل للتحكم به مباشرة من هنا.",
  sources: "المصادر",
  autoSource: "تلقائي",
  masterOutput: "الصوت الرئيسي",
  outputDevice: "جهاز الإخراج",
  appMixer: "مستوى صوت التطبيقات",
  noAudioApps: "لا توجد تطبيقات صوتية نشطة",
  muted: "مكتوم",
  mute: "كتم",
  unmute: "إلغاء الكتم",
  play: "تشغيل",
  pause: "إيقاف مؤقت",
  previous: "السابق",
  next: "التالي",
  settingsTitle: "التفضيلات",
  languageLabel: "اللغة",
  themeLabel: "المظهر",
  themes: {
    obsidian: "أوبسيديان ذهبي",
    slate: "أزرق قطبي",
    emerald: "زمردي",
  },
  taskbarWidgetLabel: "إظهار شريط المهام المصغر",
  resetWidgetPos: "إعادة ضبط الموقع",
  hideFullscreenLabel: "إخفاء في وضع ملء الشاشة",
  launchStartupLabel: "تشغيل مع بدء النظام",
  hotkeyPlayPause: "اختصار التشغيل / الإيقاف",
  hotkeyMute: "اختصار كتم الصوت",
  pressShortcut: "اضغط المفاتيح...",
  closeLabel: "إغلاق",
};

export function getCopy(lang: Language): Copy {
  return lang === "ar" ? AR : EN;
}
