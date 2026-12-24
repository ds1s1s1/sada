import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

interface EnvInfo {
  defaultDir: string;
  isUpgrade: boolean;
  installedVersion: string | null;
  targetVersion: string;
  desktopShortcut: boolean;
  startMenuShortcut: boolean;
  launchStartup: boolean;
}

interface ProgressPayload {
  percent: number;
  status: string;
}

const COPY = {
  en: {
    title: "Sada",
    subtitle: "Universal Taskbar Audio & Media Control Hub",
    install: "Install Sada",
    upgrade: "Express Upgrade",
    installing: "Installing...",
    doneTitle: "Sada is ready",
    doneSub: "Launch it and look for it on your taskbar.",
    launch: "Launch Sada",
    failed: "Sada could not be installed",
    failedHint: "Close Sada if it is running, then try again.",
    retry: "Try Again",
    close: "Close",
    dest: "Install Folder",
    desktop: "Desktop shortcut",
    startMenu: "Start Menu shortcut",
    startup: "Launch on Windows startup",
    steps: {
      closing_running: "Stopping running instance...",
      extracting: "Extracting Sada binary...",
      registering: "Registering shortcuts & uninstaller...",
      done: "Completed",
    } as Record<string, string>,
  },
  ar: {
    title: "صدى",
    subtitle: "محور التحكم الشامل بالصوتيات والوسائط",
    install: "تثبيت صدى",
    upgrade: "ترقية سريعة",
    installing: "جارٍ التثبيت...",
    doneTitle: "صدى جاهز الآن",
    doneSub: "شغّله وستجده على شريط المهام.",
    launch: "تشغيل صدى",
    failed: "تعذّر تثبيت صدى",
    failedHint: "أغلق صدى إن كان يعمل، ثم أعد المحاولة.",
    retry: "إعادة المحاولة",
    close: "إغلاق",
    dest: "مجلد التثبيت",
    desktop: "اختصار على سطح المكتب",
    startMenu: "اختصار في قائمة ابدأ",
    startup: "تشغيل تلقائي مع بدء ويندوز",
    steps: {
      closing_running: "إيقاف النسخة قيد التشغيل...",
      extracting: "استخراج ملفات صدى...",
      registering: "تسجيل الاختصارات وأداة الإزالة...",
      done: "اكتمل",
    } as Record<string, string>,
  },
};

export function App() {
  const [lang, setLang] = useState<"en" | "ar">(() =>
    navigator.language.toLowerCase().startsWith("ar") ? "ar" : "en",
  );
  const [env, setEnv] = useState<EnvInfo | null>(null);
  const [desktop, setDesktop] = useState(true);
  const [startMenu, setStartMenu] = useState(true);
  const [startup, setStartup] = useState(true);
  const [phase, setPhase] = useState<"ready" | "working" | "done" | "error">("ready");
  const [progress, setProgress] = useState<ProgressPayload>({ percent: 0, status: "" });
  const [errMsg, setErrMsg] = useState("");

  useEffect(() => {
    void invoke<EnvInfo>("get_env_info").then((info) => {
      setEnv(info);
      setDesktop(info.desktopShortcut);
      setStartMenu(info.startMenuShortcut);
      setStartup(info.launchStartup);
    });
    const unlisten = listen<ProgressPayload>("setup://progress", (e) => {
      setProgress(e.payload);
    });
    return () => {
      void unlisten.then((u) => u());
    };
  }, []);

  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);

  const t = COPY[lang];
  const isRtl = lang === "ar";

  const startInstall = async () => {
    if (!env) return;
    setPhase("working");
    try {
      await invoke("run_install", {
        options: {
          desktopShortcut: desktop,
          startMenuShortcut: startMenu,
          launchStartup: startup,
        },
      });
      setPhase("done");
    } catch (e) {
      setErrMsg(String(e));
      setPhase("error");
    }
  };

  return (
    <div
      dir={isRtl ? "rtl" : "ltr"}
      className="flex h-[420px] w-[560px] flex-col justify-between bg-[#07080C] p-6 text-[#F4F6FB]"
      style={{
        backgroundImage:
          "radial-gradient(circle at 85% 0%, rgba(230,185,94,0.09) 0%, transparent 55%)",
      }}
    >
      {/* Draggable Titlebar */}
      <header
        onMouseDown={() => void getCurrentWindow().startDragging()}
        className="flex cursor-grab items-center justify-between active:cursor-grabbing"
      >
        <div className="flex items-center gap-3">
          <svg width="32" height="32" viewBox="0 0 256 256" fill="none">
            <rect
              x="12"
              y="12"
              width="232"
              height="232"
              rx="56"
              fill="#0E1118"
              stroke="#E6B95E"
              strokeOpacity="0.32"
              strokeWidth="6"
            />
            <rect x="74" y="106" width="14" height="44" rx="7" fill="#E6B95E" fillOpacity="0.72" />
            <rect x="98" y="84" width="14" height="88" rx="7" fill="#E6B95E" fillOpacity="0.9" />
            <rect x="121" y="64" width="14" height="128" rx="7" fill="#E6B95E" />
            <rect x="144" y="84" width="14" height="88" rx="7" fill="#E6B95E" fillOpacity="0.9" />
            <rect x="168" y="106" width="14" height="44" rx="7" fill="#E6B95E" fillOpacity="0.72" />
          </svg>
          <div>
            <div className="flex items-center gap-2">
              <h1 className="text-[16px] font-bold text-white">{t.title}</h1>
              <span className="rounded-full bg-[#E6B95E]/15 px-2 py-0.5 text-[10px] font-semibold text-[#E6B95E]">
                {env ? `v${env.targetVersion}` : "…"}
              </span>
            </div>
            <p className="text-[11.5px] text-white/50">{t.subtitle}</p>
          </div>
        </div>

        <div onMouseDown={(e) => e.stopPropagation()} className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => setLang(lang === "ar" ? "en" : "ar")}
            className="rounded-lg border border-white/10 bg-white/5 px-2.5 py-1 text-[11px] font-semibold text-white/80 hover:bg-white/10"
          >
            {lang === "ar" ? "EN" : "عربي"}
          </button>
          <button
            type="button"
            aria-label={t.close}
            disabled={phase === "working"}
            onClick={() => void invoke("close_setup")}
            className="flex h-7 w-7 items-center justify-center rounded-lg border border-white/10 bg-white/5 text-white/70 hover:bg-white/12 hover:text-white disabled:opacity-40"
          >
            ×
          </button>
        </div>
      </header>

      {/* Body */}
      <main className="my-4 flex-1 rounded-2xl border border-white/8 bg-[#0E1118] p-5">
        {phase === "ready" && (
          <div className="flex h-full flex-col justify-between">
            <div>
              <div className="text-[11px] font-semibold text-white/60">{t.dest}</div>
              <div
                dir="ltr"
                title={env?.defaultDir}
                className="mt-1 truncate rounded-xl border border-white/8 bg-[#151924] px-3 py-2 text-[12px] text-white/80"
              >
                {env?.defaultDir ?? "..."}
              </div>
            </div>

            <div className="flex flex-col gap-2.5">
              <CheckItem label={t.desktop} checked={desktop} onChange={setDesktop} />
              <CheckItem label={t.startMenu} checked={startMenu} onChange={setStartMenu} />
              <CheckItem label={t.startup} checked={startup} onChange={setStartup} />
            </div>
          </div>
        )}

        {phase === "working" && (
          <div className="flex h-full flex-col items-center justify-center gap-4">
            <div className="w-full overflow-hidden rounded-full bg-white/10 h-2">
              <div
                role="progressbar"
                aria-valuenow={progress.percent}
                className="h-full rounded-full bg-[#E6B95E] transition-all duration-200"
                style={{ width: `${progress.percent}%` }}
              />
            </div>
            <div className="flex w-full items-center justify-between text-[12px] text-white/75">
              <span>{t.steps[progress.status] ?? t.installing}</span>
              <span className="tabular-nums font-semibold text-[#E6B95E]">{progress.percent}%</span>
            </div>
          </div>
        )}

        {phase === "done" && (
          <div className="flex h-full flex-col items-center justify-center text-center">
            <div className="flex h-12 w-12 items-center justify-center rounded-full bg-[#E6B95E]/15 text-[#E6B95E] text-[20px]">
              ✓
            </div>
            <h2 className="mt-3 text-[16px] font-bold text-white">{t.doneTitle}</h2>
            <p className="mt-1 text-[12px] text-white/55">{t.doneSub}</p>
          </div>
        )}

        {phase === "error" && (
          <div role="alert" className="flex h-full flex-col items-center justify-center text-center">
            <h2 className="text-[16px] font-bold text-rose-300">{t.failed}</h2>
            <p className="mt-1 text-[12px] text-white/75">{t.failedHint}</p>
            <p dir="ltr" className="mt-3 max-w-full text-[11px] break-words text-white/55 select-text">
              {errMsg}
            </p>
          </div>
        )}
      </main>

      {/* Footer */}
      <footer className="flex items-center justify-end gap-2.5">
        {(phase === "ready" || phase === "error") && (
          <button
            type="button"
            disabled={!env}
            onClick={() => void startInstall()}
            className="rounded-xl bg-[#E6B95E] px-5 py-2.5 text-[13px] font-bold text-[#07080C] transition-transform hover:scale-[1.02] active:scale-[0.98]"
          >
            {phase === "error" ? t.retry : env?.isUpgrade ? t.upgrade : t.install}
          </button>
        )}
        {phase === "done" && env && (
          <>
            <button
              type="button"
              onClick={() => void invoke("close_setup")}
              className="rounded-xl border border-white/10 bg-white/5 px-4 py-2 text-[12.5px] font-semibold text-white/75 hover:bg-white/10"
            >
              {t.close}
            </button>
            <button
              type="button"
              onClick={() => void invoke("launch_installed")}
              className="rounded-xl bg-[#E6B95E] px-5 py-2 text-[12.5px] font-bold text-[#07080C]"
            >
              {t.launch}
            </button>
          </>
        )}
      </footer>
    </div>
  );
}

function CheckItem({
  label,
  checked,
  onChange,
}: {
  label: string;
  checked: boolean;
  onChange: (v: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked}
      onClick={() => onChange(!checked)}
      className="flex items-center gap-2.5 text-start text-[12.5px] text-white/80 hover:text-white"
    >
      <span
        aria-hidden="true"
        className={`flex h-4 w-4 items-center justify-center rounded border text-[10px] ${
          checked
            ? "border-[#E6B95E] bg-[#E6B95E] text-[#07080C]"
            : "border-white/25 bg-transparent"
        }`}
      >
        {checked ? "✓" : ""}
      </span>
      <span>{label}</span>
    </button>
  );
}
