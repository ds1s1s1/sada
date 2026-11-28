use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Emitter, Manager};
use winreg::enums::*;
use winreg::RegKey;
use zip::ZipArchive;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SFX_MAGIC: &[u8; 8] = b"SADASFX1";
const TARGET_VERSION: &str = env!("SADA_APP_VERSION");
const UNINSTALL_REG_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Sada";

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
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallOptions {
    dest_dir: String,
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
    if zip_start + zip_len + 24 != file_len {
        return Err("Corrupt SFX payload bounds".to_string());
    }
    Ok((zip_start, zip_len))
}

fn extract_payload_to(dest_dir: &Path) -> Result<usize, String> {
    let exe_path = std::env::current_exe().map_err(|e| e.to_string())?;
    let (zip_start, zip_len) = read_sfx_payload(&exe_path)?;
    let f = File::open(&exe_path).map_err(|e| e.to_string())?;
    let reader = SliceReader::new(f, zip_start, zip_len).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(reader).map_err(|e| format!("ZIP open failed: {e}"))?;

    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let count = archive.len();
    for i in 0..count {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = dest_dir.join(rel);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out_file = File::create(&out_path).map_err(|e| e.to_string())?;
        io::copy(&mut entry, &mut out_file).map_err(|e| e.to_string())?;
        out_file.flush().map_err(|e| e.to_string())?;
    }

    let uninstall_cmd = dest_dir.join("Uninstall-Sada.cmd");
    let cmd_body = format!(
        "@echo off\r\n\
         taskkill /IM Sada.exe /F >nul 2>&1\r\n\
         reg delete \"HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\" /v Sada /f >nul 2>&1\r\n\
         reg delete \"HKCU\\{UNINSTALL_REG_PATH}\" /f >nul 2>&1\r\n\
         del \"%USERPROFILE%\\Desktop\\Sada.lnk\" >nul 2>&1\r\n\
         del \"%APPDATA%\\Microsoft\\Windows\\Start Menu\\Programs\\Sada.lnk\" >nul 2>&1\r\n\
         start \"\" /b cmd /c \"timeout /t 1 /nobreak >nul & rmdir /s /q \\\"{dir}\\\"\"\r\n",
        dir = dest_dir.display()
    );
    fs::write(&uninstall_cmd, cmd_body).map_err(|e| e.to_string())?;
    Ok(count)
}

fn create_shortcut(lnk_path: &Path, target_exe: &Path) {
    if let Some(parent) = lnk_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let ps = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.Save()",
        lnk_path.display().to_string().replace('\'', "''"),
        target_exe.display().to_string().replace('\'', "''"),
        target_exe.parent().unwrap_or(Path::new(".")).display().to_string().replace('\'', "''")
    );
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

#[tauri::command]
fn get_env_info() -> EnvInfo {
    let default_dir = default_install_dir();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let installed_version = hkcu
        .open_subkey(UNINSTALL_REG_PATH)
        .ok()
        .and_then(|k| k.get_value::<String, _>("DisplayVersion").ok());
    let is_upgrade = installed_version.is_some() || default_dir.join("Sada.exe").exists();
    EnvInfo {
        default_dir: default_dir.to_string_lossy().to_string(),
        is_upgrade,
        installed_version,
        target_version: TARGET_VERSION.to_string(),
    }
}

#[tauri::command]
fn run_install(app: AppHandle, options: InstallOptions) -> Result<(), String> {
    let dest = PathBuf::from(&options.dest_dir);
    let _ = app.emit(
        "setup://progress",
        ProgressPayload {
            percent: 15,
            status: "closing_running".to_string(),
        },
    );

    let _ = Command::new("taskkill")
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
    extract_payload_to(&dest)?;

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

    if options.launch_startup {
        if let Ok((run_key, _)) =
            hkcu.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
        {
            let _ = run_key.set_value("Sada", &format!("\"{}\"", exe_path.display()));
        }
    }

    if options.desktop_shortcut {
        if let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            create_shortcut(&profile.join("Desktop").join("Sada.lnk"), &exe_path);
        }
    }

    if options.start_menu_shortcut {
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            create_shortcut(
                &appdata
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs")
                    .join("Sada.lnk"),
                &exe_path,
            );
        }
    }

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
fn launch_installed(app: AppHandle, dest_dir: String) -> Result<(), String> {
    let exe = PathBuf::from(dest_dir).join("Sada.exe");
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
        match extract_payload_to(&target) {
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
