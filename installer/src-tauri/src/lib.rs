use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use windows::core::{h, w, Interface, HSTRING};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
use winreg::enums::*;
use winreg::RegKey;
use zip::ZipArchive;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SFX_MAGIC: &[u8; 8] = b"SADASFX1";
const TARGET_VERSION: &str = env!("SADA_APP_VERSION");
const UNINSTALL_REG_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Sada";
const RUN_REG_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Removes only what Sada put on the PC. It finds its folder through %~dp0, because cmd cannot
/// read a path with Arabic letters written inside the file. Settings in %APPDATA%\Sada stay.
const UNINSTALL_SCRIPT: &str = "@echo off\r\n\
    \"%SystemRoot%\\System32\\taskkill.exe\" /IM Sada.exe /F >nul 2>&1\r\n\
    \"%SystemRoot%\\System32\\reg.exe\" delete \"HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\" /v Sada /f >nul 2>&1\r\n\
    \"%SystemRoot%\\System32\\reg.exe\" delete \"HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Sada\" /f >nul 2>&1\r\n\
    \"%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -NoProfile -Command \"foreach ($f in 'Desktop','Programs') { Remove-Item -LiteralPath (Join-Path ([Environment]::GetFolderPath($f)) 'Sada.lnk') -ErrorAction SilentlyContinue }\"\r\n\
    cd /d \"%SystemRoot%\"\r\n\
    \"%SystemRoot%\\System32\\ping.exe\" -n 3 127.0.0.1 >nul\r\n\
    if defined LOCALAPPDATA rmdir /s /q \"%LOCALAPPDATA%\\app.sada.hub\" 2>nul\r\n\
    if defined LOCALAPPDATA rmdir /s /q \"%LOCALAPPDATA%\\app.sada.setup\" 2>nul\r\n\
    del /f /q \"%~dp0Sada.exe\" 2>nul\r\n\
    (goto) 2>nul & del /f /q \"%~f0\" & rmdir \"%~dp0.\" 2>nul\r\n";

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: isize,
        dw_attribute: u32,
        pv_attribute: *const std::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
}

fn apply_native_dwm_frame(window: &tauri::WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        let raw = hwnd.0 as isize;
        let dark_mode: u32 = 1;
        let corner_round: u32 = 2; // DWMWCP_ROUND
        let obsidian_colorref: u32 = 0x000C_0807;
        unsafe {
            let _ = DwmSetWindowAttribute(raw, 20, (&dark_mode as *const u32).cast(), 4);
            let _ = DwmSetWindowAttribute(raw, 33, (&corner_round as *const u32).cast(), 4);
            let _ = DwmSetWindowAttribute(raw, 34, (&obsidian_colorref as *const u32).cast(), 4);
            let _ = DwmSetWindowAttribute(raw, 35, (&obsidian_colorref as *const u32).cast(), 4);
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EnvInfo {
    default_dir: String,
    is_upgrade: bool,
    installed_version: Option<String>,
    target_version: String,
    desktop_shortcut: bool,
    start_menu_shortcut: bool,
    launch_startup: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallOptions {
    desktop_shortcut: bool,
    start_menu_shortcut: bool,
    launch_startup: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProgressPayload {
    percent: u8,
    status: String,
}

struct SliceReader<R: Read + Seek> {
    inner: R,
    start: u64,
    len: u64,
    pos: u64,
}

impl<R: Read + Seek> SliceReader<R> {
    fn new(mut inner: R, start: u64, len: u64) -> io::Result<Self> {
        inner.seek(SeekFrom::Start(start))?;
        Ok(Self {
            inner,
            start,
            len,
            pos: 0,
        })
    }
}

impl<R: Read + Seek> Read for SliceReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let max = (self.len - self.pos).min(buf.len() as u64) as usize;
        let n = self.inner.read(&mut buf[..max])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for SliceReader<R> {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        let next: i64 = match style {
            SeekFrom::Start(v) => v as i64,
            SeekFrom::End(v) => self.len as i64 + v,
            SeekFrom::Current(v) => self.pos as i64 + v,
        };
        if next < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Negative seek"));
        }
        self.pos = (next as u64).min(self.len);
        self.inner.seek(SeekFrom::Start(self.start + self.pos))?;
        Ok(self.pos)
    }
}

fn default_install_dir() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Program Files"));
    local.join("Programs").join("Sada")
}

fn read_sfx_payload(exe_path: &Path) -> Result<(u64, u64), String> {
    let mut f = File::open(exe_path).map_err(|e| format!("Open setup exe failed: {e}"))?;
    let file_len = f.metadata().map_err(|e| e.to_string())?.len();
    if file_len < 24 {
        return Err("Missing SFX trailer".to_string());
    }
    f.seek(SeekFrom::End(-24)).map_err(|e| e.to_string())?;
    let mut trailer = [0u8; 24];
    f.read_exact(&mut trailer).map_err(|e| e.to_string())?;
    if &trailer[16..24] != SFX_MAGIC {
        return Err("Invalid SFX magic trailer".to_string());
    }
    let zip_start = u64::from_le_bytes(trailer[0..8].try_into().unwrap());
    let zip_len = u64::from_le_bytes(trailer[8..16].try_into().unwrap());
    if zip_start.checked_add(zip_len).and_then(|n| n.checked_add(24)) != Some(file_len) {
        return Err("Corrupt SFX payload bounds".to_string());
    }
    Ok((zip_start, zip_len))
}

fn extract_payload_to(exe_path: &Path, dest_dir: &Path) -> Result<usize, String> {
    let (zip_start, zip_len) = read_sfx_payload(exe_path)?;
    let f = File::open(exe_path).map_err(|e| e.to_string())?;
    let reader = SliceReader::new(f, zip_start, zip_len).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(reader).map_err(|e| format!("ZIP open failed: {e}"))?;

    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let count = archive.len();
    for i in 0..count {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out_path = dest_dir.join(rel);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        // The installed copy stays usable until the new one is complete.
        let new_path = out_path.with_extension("new");
        let mut out_file = File::create(&new_path).map_err(|e| e.to_string())?;
        let copied = io::copy(&mut entry, &mut out_file).and_then(|_| out_file.sync_all());
        drop(out_file);
        copied
            .and_then(|_| replace_file(&new_path, &out_path))
            .map_err(|e| {
                let _ = fs::remove_file(&new_path);
                format!("{}: {e}", out_path.display())
            })?;
    }

    fs::write(dest_dir.join("Uninstall-Sada.cmd"), UNINSTALL_SCRIPT).map_err(|e| e.to_string())?;
    Ok(count)
}

/// Windows keeps the old Sada.exe locked for a moment after it was stopped.
fn replace_file(new: &Path, target: &Path) -> io::Result<()> {
    let mut result = fs::rename(new, target);
    for _ in 0..20 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
        result = fs::rename(new, target);
    }
    result
}

fn create_shortcut(lnk_path: &Path, target_exe: &Path) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target_exe))?;
        if let Some(dir) = target_exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir))?;
        }
        link.cast::<IPersistFile>()?
            .Save(&HSTRING::from(lnk_path), true)
    }
}

/// OneDrive often moves the Desktop, so its place comes from Windows and not from %USERPROFILE%.
fn shortcut_paths(app: &AppHandle) -> (Option<PathBuf>, Option<PathBuf>) {
    let desktop = app.path().desktop_dir().ok();
    let programs = app
        .path()
        .data_dir()
        .ok()
        .map(|d| d.join(r"Microsoft\Windows\Start Menu\Programs"));
    (
        desktop.map(|d| d.join("Sada.lnk")),
        programs.map(|d| d.join("Sada.lnk")),
    )
}

fn set_shortcut(lnk_path: Option<PathBuf>, target_exe: &Path, wanted: bool) {
    let Some(lnk_path) = lnk_path else {
        return;
    };
    if wanted {
        let _ = create_shortcut(&lnk_path, target_exe);
    } else {
        let _ = fs::remove_file(&lnk_path);
    }
}

#[tauri::command]
fn get_env_info(app: AppHandle) -> EnvInfo {
    let default_dir = default_install_dir();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let installed_version = hkcu
        .open_subkey(UNINSTALL_REG_PATH)
        .ok()
        .and_then(|k| k.get_value::<String, _>("DisplayVersion").ok());
    let is_upgrade = installed_version.is_some() || default_dir.join("Sada.exe").exists();
    // An upgrade starts from the choices that are in effect now.
    let (desktop, start_menu) = shortcut_paths(&app);
    let exists = |lnk: Option<PathBuf>| !is_upgrade || lnk.is_some_and(|p| p.exists());
    let starts_with_windows = hkcu
        .open_subkey(RUN_REG_PATH)
        .is_ok_and(|k| k.get_raw_value("Sada").is_ok());
    EnvInfo {
        desktop_shortcut: exists(desktop),
        start_menu_shortcut: exists(start_menu),
        launch_startup: !is_upgrade || starts_with_windows,
        default_dir: default_dir.to_string_lossy().to_string(),
        is_upgrade,
        installed_version,
        target_version: TARGET_VERSION.to_string(),
    }
}

#[tauri::command(async)]
fn run_install(app: AppHandle, options: InstallOptions) -> Result<(), String> {
    let dest = default_install_dir();
    let _ = app.emit(
        "setup://progress",
        ProgressPayload {
            percent: 15,
            status: "closing_running".to_string(),
        },
    );

    // Full path: a bare name would first be looked for next to the setup, in Downloads.
    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let _ = Command::new(PathBuf::from(system_root).join(r"System32\taskkill.exe"))
        .args(["/IM", "Sada.exe", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();

    let _ = app.emit(
        "setup://progress",
        ProgressPayload {
            percent: 45,
            status: "extracting".to_string(),
        },
    );
    let setup_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    extract_payload_to(&setup_exe, &dest)?;

    let exe_path = dest.join("Sada.exe");
    let _ = app.emit(
        "setup://progress",
        ProgressPayload {
            percent: 80,
            status: "registering".to_string(),
        },
    );

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok((key, _)) = hkcu.create_subkey(UNINSTALL_REG_PATH) {
        let _ = key.set_value("DisplayName", &"Sada (صدى)");
        let _ = key.set_value("DisplayVersion", &TARGET_VERSION);
        let _ = key.set_value("Publisher", &"Sada Contributors");
        let _ = key.set_value("InstallLocation", &dest.to_string_lossy().to_string());
        let _ = key.set_value(
            "UninstallString",
            &format!("\"{}\"", dest.join("Uninstall-Sada.cmd").display()),
        );
        let _ = key.set_value("DisplayIcon", &exe_path.to_string_lossy().to_string());
        let _ = key.set_value("NoModify", &1u32);
        let _ = key.set_value("NoRepair", &1u32);
    }

    if let Ok((run_key, _)) = hkcu.create_subkey(RUN_REG_PATH) {
        let _ = if options.launch_startup {
            run_key.set_value("Sada", &format!("\"{}\"", exe_path.display()))
        } else {
            run_key.delete_value("Sada")
        };
    }

    let (desktop, start_menu) = shortcut_paths(&app);
    set_shortcut(desktop, &exe_path, options.desktop_shortcut);
    set_shortcut(start_menu, &exe_path, options.start_menu_shortcut);

    let _ = app.emit(
        "setup://progress",
        ProgressPayload {
            percent: 100,
            status: "done".to_string(),
        },
    );
    Ok(())
}

#[tauri::command]
fn launch_installed(app: AppHandle) -> Result<(), String> {
    let exe = default_install_dir().join("Sada.exe");
    Command::new(&exe)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Failed to launch Sada: {e}"))?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn close_setup(app: AppHandle) {
    app.exit(0);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--sfx-selftest") {
        let target = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("sada-install-test"));
        let extracted = std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|exe| extract_payload_to(&exe, &target));
        match extracted {
            Ok(files) => {
                let exe = target.join("Sada.exe");
                let uninstall = target.join("Uninstall-Sada.cmd");
                assert!(exe.exists(), "Extracted Sada.exe missing");
                assert!(uninstall.exists(), "Uninstall-Sada.cmd missing");
                let size = fs::metadata(&exe).map(|m| m.len()).unwrap_or(0);
                assert!(size > 100_000, "Extracted Sada.exe unexpectedly small: {size}");
                println!(
                    "SFX_SELFTEST_OK files={files} exe={} bytes={size}",
                    exe.display()
                );
                return;
            }
            Err(e) => {
                eprintln!("SFX_SELFTEST_FAILED: {e}");
                std::process::exit(1);
            }
        }
    }

    // Without WebView2 the window cannot open, and the setup would just seem to do nothing.
    if tauri::webview_version().is_err() {
        unsafe {
            MessageBoxW(
                None,
                w!("Sada needs the Microsoft Edge WebView2 Runtime. Install it from:\nhttps://go.microsoft.com/fwlink/p/?LinkId=2124703\n\nيحتاج صدى إلى Microsoft Edge WebView2. ثبّته من الرابط أعلاه ثم أعد المحاولة."),
                h!("Sada Setup"),
                MB_ICONERROR,
            );
        }
        return;
    }

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_env_info,
            run_install,
            launch_installed,
            close_setup
        ])
        .setup(|app| {
            if let Some(win) = app.get_webview_window("main") {
                apply_native_dwm_frame(&win);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Failed to run Sada Setup");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("sada setup صدى {name} {}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, name: &str, body: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, body).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn setup_file(dir: &TempDir, entries: &[(&str, &[u8])]) -> PathBuf {
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for (name, body) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(body).unwrap();
        }
        let zip = zip.finish().unwrap().into_inner();
        let stub = b"stub of the setup program";
        let mut all = stub.to_vec();
        all.extend_from_slice(&zip);
        all.extend_from_slice(&(stub.len() as u64).to_le_bytes());
        all.extend_from_slice(&(zip.len() as u64).to_le_bytes());
        all.extend_from_slice(SFX_MAGIC);
        dir.file("Setup.exe", &all)
    }

    #[test]
    fn installs_into_a_path_with_spaces_and_arabic() {
        let tmp = TempDir::new("install");
        let body = vec![7u8; 300_000];
        let setup = setup_file(&tmp, &[("Sada.exe", &body)]);
        let dest = tmp.0.join("Programs").join("Sada");
        assert_eq!(extract_payload_to(&setup, &dest), Ok(1));
        assert_eq!(fs::read(dest.join("Sada.exe")).unwrap(), body);
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 2, "only the app and its uninstaller");
    }

    #[test]
    fn upgrade_waits_until_the_old_program_is_closed() {
        let tmp = TempDir::new("upgrade");
        let setup = setup_file(&tmp, &[("Sada.exe", b"new")]);
        let old = tmp.file("app/Sada.exe", b"old");
        let lock = fs::OpenOptions::new().read(true).share_mode(1).open(&old).unwrap();
        let closer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            drop(lock);
        });
        assert_eq!(extract_payload_to(&setup, old.parent().unwrap()), Ok(1));
        closer.join().unwrap();
        assert_eq!(fs::read(&old).unwrap(), b"new");
    }

    #[test]
    fn failed_upgrade_keeps_the_old_program() {
        let tmp = TempDir::new("locked");
        let setup = setup_file(&tmp, &[("Sada.exe", b"new")]);
        let old = tmp.file("app/Sada.exe", b"old");
        let _lock = fs::OpenOptions::new().read(true).share_mode(1).open(&old).unwrap();
        assert!(extract_payload_to(&setup, old.parent().unwrap()).is_err());
        assert_eq!(fs::read(&old).unwrap(), b"old");
        assert!(!old.with_extension("new").exists());
    }

    #[test]
    fn archive_entries_cannot_leave_the_install_folder() {
        let tmp = TempDir::new("traversal");
        let setup = setup_file(
            &tmp,
            &[("../evil.txt", b"x"), ("..\\evil2.txt", b"x"), ("C:/evil3.txt", b"x"), ("ok.txt", b"x")],
        );
        let dest = tmp.0.join("app");
        extract_payload_to(&setup, &dest).unwrap();
        assert!(dest.join("ok.txt").exists());
        assert!(!tmp.0.join("evil.txt").exists());
        assert!(!tmp.0.join("evil2.txt").exists());
        assert!(!Path::new("C:/evil3.txt").exists());
    }

    #[test]
    fn damaged_downloads_are_refused() {
        let tmp = TempDir::new("damaged");
        let good = fs::read(setup_file(&tmp, &[("Sada.exe", b"body")])).unwrap();
        let mut bad_bounds = good.clone();
        let at = good.len() - 24;
        bad_bounds[at..at + 16].fill(0xFF);
        for (i, bytes) in [&good[..good.len() - 1], &good[..10], &[], &bad_bounds].iter().enumerate() {
            let path = tmp.file(&format!("bad{i}.exe"), bytes);
            assert!(read_sfx_payload(&path).is_err(), "case {i}");
        }
        assert!(read_sfx_payload(&tmp.0.join("missing.exe")).is_err());
    }

    #[test]
    fn slice_reader_never_reads_past_the_archive() {
        let mut r = SliceReader::new(io::Cursor::new(b"--payload--".to_vec()), 2, 7).unwrap();
        let mut text = String::new();
        r.read_to_string(&mut text).unwrap();
        assert_eq!(text, "payload");
        assert_eq!(r.seek(SeekFrom::End(-4)).unwrap(), 3);
        text.clear();
        r.read_to_string(&mut text).unwrap();
        assert_eq!(text, "load");
        assert!(r.seek(SeekFrom::Current(-100)).is_err());
    }

    #[test]
    fn shortcuts_work_with_names_outside_the_system_codepage() {
        let tmp = TempDir::new("shortcut");
        let exe = tmp.file("تطبيق 音楽/Sada.exe", b"x");
        let lnk = tmp.0.join("Sada.lnk");
        create_shortcut(&lnk, &exe).unwrap();
        let mut buf = [0u16; 400];
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.cast::<IPersistFile>()
                .unwrap()
                .Load(&HSTRING::from(lnk.as_path()), windows::Win32::System::Com::STGM_READ)
                .unwrap();
            link.GetPath(&mut buf, std::ptr::null_mut(), 0).unwrap();
        }
        let len = buf.iter().position(|c| *c == 0).unwrap();
        assert_eq!(PathBuf::from(String::from_utf16_lossy(&buf[..len])), exe);
    }

    /// Runs the real script without its lines for processes, registry and shortcuts.
    fn run_uninstaller(tmp: &TempDir, dir: &Path) {
        let safe: String = UNINSTALL_SCRIPT
            .lines()
            .filter(|l| !["taskkill", "reg.exe", "powershell"].iter().any(|t| l.contains(t)))
            .map(|l| format!("{l}\r\n"))
            .collect();
        let script = dir.join("Uninstall-Sada.cmd");
        fs::write(&script, safe).unwrap();
        Command::new("cmd")
            .arg("/c")
            .arg(&script)
            .env("LOCALAPPDATA", tmp.0.join("Local"))
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .unwrap();
    }

    #[test]
    fn uninstaller_removes_the_app_and_its_folder() {
        let tmp = TempDir::new("uninstall");
        let exe = tmp.file("Programs/Sada/Sada.exe", b"x");
        let cache = tmp.file("Local/app.sada.hub/EBWebView/cache", b"x");
        let other = tmp.file("Local/other-app/data", b"x");
        run_uninstaller(&tmp, exe.parent().unwrap());
        assert!(!exe.parent().unwrap().exists());
        assert!(!cache.exists());
        assert!(other.exists());
        assert!(tmp.0.join("Programs").exists());
    }

    #[test]
    fn uninstaller_keeps_files_it_did_not_install() {
        let tmp = TempDir::new("uninstall keep");
        let exe = tmp.file("Sada/Sada.exe", b"x");
        let mine = tmp.file("Sada/my notes.txt", b"x");
        run_uninstaller(&tmp, exe.parent().unwrap());
        assert!(!exe.exists());
        assert!(mine.exists());
        assert!(!tmp.0.join("Sada/Uninstall-Sada.cmd").exists());
    }

    #[test]
    fn uninstaller_covers_every_place_the_setup_writes_to() {
        for part in [
            format!("HKCU\\{UNINSTALL_REG_PATH}\" /f"),
            format!("HKCU\\{RUN_REG_PATH}\" /v Sada"),
            "'Desktop','Programs'".to_string(),
        ] {
            assert!(UNINSTALL_SCRIPT.contains(&part), "{part}");
        }
        assert!(UNINSTALL_SCRIPT.is_ascii(), "cmd reads the file in the system codepage");
    }
}
