import type { Language, ThemeId } from "./types";

export interface Copy {
  appName: string;
  tagline: string;
  tabMedia: string;
  tabMixer: string;
  tabSettings: string;
  noActiveMedia: string;
  noActiveMediaHint: string;
  autoSource: string;
  masterOutput: string;
  outputDevice: string;
  seek: string;
  appMixer: string;
  noAudioApps: string;
  muted: string;
  mute: string;
  unmute: string;
  play: string;
  pause: string;
  previous: string;
  next: string;
  themeLabel: string;
  themes: Record<ThemeId, string>;
  taskbarWidgetLabel: string;
  resetWidgetPos: string;
  hideFullscreenLabel: string;
  launchStartupLabel: string;
  hotkeyPlayPause: string;
  hotkeyMute: string;
  pressShortcut: string;
  hotkeyTaken: string;
  closeLabel: string;
}

const EN: Copy = {
  appName: "Sada",
  tagline: "Taskbar Audio & Media Hub",
  tabMedia: "Playback",
  tabMixer: "Mixer",
  tabSettings: "Settings",
  noActiveMedia: "No active media session",
  noActiveMediaHint: "Start playback in any browser, player, or app to control it here.",
  autoSource: "Auto",
  masterOutput: "Master Volume",
  outputDevice: "Output Device",
  seek: "Playback position",
  appMixer: "Per-App Volume",
  noAudioApps: "No active audio streams",
  muted: "Muted",
  mute: "Mute",
  unmute: "Unmute",
  play: "Play",
  pause: "Pause",
  previous: "Previous",
  next: "Next",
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
  hotkeyTaken: "This shortcut is already in use. Pick another one.",
  closeLabel: "Close",
};

const AR: Copy = {
  appName: "صدى",
  tagline: "محور التحكم بالصوتيات والوسائط",
  tabMedia: "التشغيل",
  tabMixer: "المازج",
  tabSettings: "الإعدادات",
  noActiveMedia: "لا يوجد شيء قيد التشغيل",
  noActiveMediaHint: "شغّل أي مقطع في المتصفح أو المشغّل للتحكم به مباشرة من هنا.",
  autoSource: "تلقائي",
  masterOutput: "الصوت الرئيسي",
  outputDevice: "جهاز الإخراج",
  seek: "موضع التشغيل",
  appMixer: "مستوى صوت التطبيقات",
  noAudioApps: "لا توجد تطبيقات صوتية نشطة",
  muted: "مكتوم",
  mute: "كتم",
  unmute: "إلغاء الكتم",
  play: "تشغيل",
  pause: "إيقاف مؤقت",
  previous: "السابق",
  next: "التالي",
  themeLabel: "المظهر",
  themes: {
    obsidian: "ذهبي",
    slate: "أزرق قطبي",
    emerald: "زمردي",
  },
  taskbarWidgetLabel: "إظهار الأداة على شريط المهام",
  resetWidgetPos: "إعادة الأداة إلى موضعها الأصلي",
  hideFullscreenLabel: "إخفاء الأداة عند ملء الشاشة",
  launchStartupLabel: "التشغيل عند بدء ويندوز",
  hotkeyPlayPause: "اختصار التشغيل / الإيقاف",
  hotkeyMute: "اختصار كتم الصوت",
  pressShortcut: "اضغط المفاتيح...",
  hotkeyTaken: "هذا الاختصار مستخدم بالفعل. اختر اختصارًا آخر.",
  closeLabel: "إغلاق",
};

export function getCopy(lang: Language): Copy {
  return lang === "ar" ? AR : EN;
}
