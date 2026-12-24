use std::collections::HashMap;
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use serde::Serialize;
use windows::core::{Interface, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateExpired, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoIncrementMTAUsage, CoTaskMemFree, CLSCTX_ALL, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AppAudioSession {
    pub pid: u32,
    pub name: String,
    pub volume: f32,
    pub muted: bool,
    pub peak: f32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AudioSnapshot {
    pub master_volume: f32,
    pub master_muted: bool,
    pub master_peak: f32,
    pub devices: Vec<AudioDeviceInfo>,
    pub app_sessions: Vec<AppAudioSession>,
}

/// Keeps the process-wide COM apartment alive, so no thread has to open and close its own.
pub(crate) fn ensure_com() {
    static MTA: Once = Once::new();
    MTA.call_once(|| {
        let _ = unsafe { CoIncrementMTAUsage() };
    });
}

fn create_enumerator() -> Option<IMMDeviceEnumerator> {
    ensure_com();
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() }
}

/// The default output, kept open between polls. Asking Windows which one is the default takes
/// about 3 ms and reading it 0.05 ms, so the question is asked less often than the peak.
struct Output {
    checked: Instant,
    enumerator: IMMDeviceEnumerator,
    id: String,
    volume: IAudioEndpointVolume,
    meter: IAudioMeterInformation,
}

// SAFETY: audio endpoint objects live in the multithreaded apartment that `ensure_com` opens.
unsafe impl Send for Output {}

static OUTPUT: Mutex<Option<Output>> = Mutex::new(None);

impl Output {
    fn open(enumerator: IMMDeviceEnumerator) -> Option<Self> {
        unsafe {
            let dev = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            Some(Self {
                checked: Instant::now(),
                id: read_device_id(&dev),
                volume: dev.Activate(CLSCTX_ALL, None).ok()?,
                meter: dev.Activate(CLSCTX_ALL, None).ok()?,
                enumerator,
            })
        }
    }

    fn is_still_default(&mut self) -> bool {
        const RECHECK: Duration = Duration::from_secs(1);
        if self.checked.elapsed() < RECHECK {
            return true;
        }
        self.checked = Instant::now();
        unsafe { self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .is_ok_and(|dev| read_device_id(&dev) == self.id)
    }

    /// Volume, mute and peak, or nothing once the device is gone.
    fn read(&self) -> Option<(f32, bool, f32)> {
        unsafe {
            let volume = self.volume.GetMasterVolumeLevelScalar().ok()?;
            let muted = self.volume.GetMute().ok()?.as_bool();
            let peak = self.meter.GetPeakValue().ok()?;
            Some((volume.clamp(0.0, 1.0), muted, peak.clamp(0.0, 1.0)))
        }
    }
}

fn read_master() -> Option<(f32, bool, f32)> {
    let mut output = OUTPUT.lock().ok()?;
    if !output.as_mut().is_some_and(Output::is_still_default) {
        *output = create_enumerator().and_then(Output::open);
    }
    let reading = output.as_ref()?.read();
    if reading.is_none() {
        *output = None;
    }
    reading
}

fn read_device_id(dev: &IMMDevice) -> String {
    unsafe {
        let Ok(pwstr) = dev.GetId() else {
            return String::new();
        };
        let s = pwstr.to_string().unwrap_or_default();
        CoTaskMemFree(Some(pwstr.0 as *const _));
        s
    }
}

fn read_device_name(dev: &IMMDevice) -> String {
    unsafe {
        let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
            return "Audio Device".to_string();
        };
        let Ok(prop) = store.GetValue(&PKEY_Device_FriendlyName) else {
            return "Audio Device".to_string();
        };
        let Ok(pwstr) = PropVariantToStringAlloc(&prop) else {
            return "Audio Device".to_string();
        };
        let name = pwstr.to_string().unwrap_or_else(|_| "Audio Device".to_string());
        CoTaskMemFree(Some(pwstr.0 as *const _));
        name
    }
}

fn resolve_process_name(pid: u32) -> String {
    if pid == 0 {
        return "System Sounds".to_string();
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return format!("App #{pid}");
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return format!("App #{pid}");
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let exe = full.rsplit('\\').next().unwrap_or(&full);
        let stem = exe
            .strip_suffix(".exe")
            .or_else(|| exe.strip_suffix(".EXE"))
            .unwrap_or(exe);
        crate::smtc::resolve_app_display_name(stem)
    }
}

/// `full` adds the output devices and the per-app mixer, which only the flyout shows.
pub fn poll_audio_snapshot(full: bool) -> AudioSnapshot {
    // Full volume when there is no output to ask.
    let (master_volume, master_muted, master_peak) = read_master().unwrap_or((1.0, false, 0.0));
    let mut snapshot = AudioSnapshot {
        master_volume,
        master_muted,
        master_peak,
        devices: Vec::new(),
        app_sessions: Vec::new(),
    };
    if !full {
        return snapshot;
    }
    let Some(enumerator) = create_enumerator() else {
        return snapshot;
    };

    unsafe {
        let default_dev = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok();
        let default_id = default_dev.as_ref().map(read_device_id).unwrap_or_default();

        // Enumerate active output devices
        if let Ok(col) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
            let count = col.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(dev) = col.Item(i) {
                    let id = read_device_id(&dev);
                    if id.is_empty() {
                        continue;
                    }
                    let name = read_device_name(&dev);
                    snapshot.devices.push(AudioDeviceInfo {
                        is_default: id == default_id,
                        id,
                        name,
                    });
                }
            }
        }

        // Enumerate per-app WASAPI sessions on default render device
        let mut by_pid: HashMap<u32, AppAudioSession> = HashMap::new();
        if let Some(ref dev) = default_dev {
            if let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) {
                if let Ok(session_enum) = mgr.GetSessionEnumerator() {
                    let count = session_enum.GetCount().unwrap_or(0);
                    for i in 0..count {
                        let Ok(ctrl) = session_enum.GetSession(i) else {
                            continue;
                        };
                        if let Ok(state) = ctrl.GetState() {
                            if state == AudioSessionStateExpired {
                                continue;
                            }
                        }
                        let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                            continue;
                        };
                        let Ok(pid) = ctrl2.GetProcessId() else {
                            continue;
                        };
                        let Ok(simple_vol) = ctrl.cast::<ISimpleAudioVolume>() else {
                            continue;
                        };
                        let volume = simple_vol.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
                        let muted = simple_vol
                            .GetMute()
                            .map(|b| b.as_bool())
                            .unwrap_or(false);
                        let peak = ctrl
                            .cast::<IAudioMeterInformation>()
                            .ok()
                            .and_then(|m| m.GetPeakValue().ok())
                            .unwrap_or(0.0)
                            .clamp(0.0, 1.0);

                        let name = resolve_process_name(pid);
                        by_pid
                            .entry(pid)
                            .and_modify(|existing| {
                                existing.peak = existing.peak.max(peak);
                            })
                            .or_insert(AppAudioSession {
                                pid,
                                name,
                                volume,
                                muted,
                                peak,
                            });
                    }
                }
            }
        }

        snapshot.app_sessions = by_pid.into_values().collect();
        sort_sessions(&mut snapshot.app_sessions);
    }
    snapshot
}

/// Alphabetical, with System Sounds (pid 0) last.
fn sort_sessions(sessions: &mut [AppAudioSession]) {
    sessions.sort_by_key(|s| (s.pid == 0, s.name.to_lowercase(), s.pid));
}

fn default_endpoint_volume() -> Option<IAudioEndpointVolume> {
    let enumerator = create_enumerator()?;
    unsafe {
        let dev = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        dev.Activate(CLSCTX_ALL, None).ok()
    }
}

pub fn set_master_volume(volume: f32) -> bool {
    default_endpoint_volume().is_some_and(|v| unsafe {
        v.SetMasterVolumeLevelScalar(volume.clamp(0.0, 1.0), std::ptr::null())
            .is_ok()
    })
}

/// 4% per wheel notch. Touchpads send many small parts of a notch.
fn volume_after_wheel(current: f32, wheel_delta: i16) -> f32 {
    (current + 0.04 * f32::from(wheel_delta) / 120.0).clamp(0.0, 1.0)
}

/// Starts from the volume the device has right now. A remembered value could belong to other
/// speakers and make headphones suddenly loud.
pub fn step_master_volume(wheel_delta: i16) -> Option<f32> {
    let endpoint = default_endpoint_volume()?;
    unsafe {
        let next = volume_after_wheel(endpoint.GetMasterVolumeLevelScalar().ok()?, wheel_delta);
        endpoint.SetMasterVolumeLevelScalar(next, std::ptr::null()).ok()?;
        Some(next)
    }
}

pub fn set_master_mute(muted: bool) -> bool {
    default_endpoint_volume().is_some_and(|v| unsafe { v.SetMute(muted, std::ptr::null()).is_ok() })
}

pub fn toggle_master_mute() -> bool {
    default_endpoint_volume().is_some_and(|v| unsafe {
        v.GetMute()
            .and_then(|muted| v.SetMute(!muted.as_bool(), std::ptr::null()))
            .is_ok()
    })
}

pub fn set_app_volume(target_pid: u32, volume: f32) -> bool {
    update_app_session(target_pid, |sv| unsafe {
        sv.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null())
            .is_ok()
    })
}

pub fn set_app_mute(target_pid: u32, muted: bool) -> bool {
    update_app_session(target_pid, |sv| unsafe {
        sv.SetMute(muted, std::ptr::null()).is_ok()
    })
}

fn update_app_session<F>(target_pid: u32, f: F) -> bool
where
    F: Fn(&ISimpleAudioVolume) -> bool,
{
    let Some(enumerator) = create_enumerator() else {
        return false;
    };
    unsafe {
        let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return false;
        };
        let Ok(session_enum) = mgr.GetSessionEnumerator() else {
            return false;
        };
        let count = session_enum.GetCount().unwrap_or(0);
        let mut updated = false;
        for i in 0..count {
            let Ok(ctrl) = session_enum.GetSession(i) else {
                continue;
            };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            if ctrl2.GetProcessId().unwrap_or(u32::MAX) == target_pid {
                if let Ok(sv) = ctrl.cast::<ISimpleAudioVolume>() {
                    if f(&sv) {
                        updated = true;
                    }
                }
            }
        }
        updated
    }
}

// Undocumented-but-standard Windows IPolicyConfig COM interface for 1-click default audio output switching.
const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

#[repr(C)]
struct IPolicyConfigVtbl {
    base: windows::core::IUnknown_Vtbl,
    get_mix_format: *const core::ffi::c_void,
    get_device_format: *const core::ffi::c_void,
    reset_device_format: *const core::ffi::c_void,
    set_device_format: *const core::ffi::c_void,
    get_processing_period: *const core::ffi::c_void,
    set_processing_period: *const core::ffi::c_void,
    get_share_mode: *const core::ffi::c_void,
    set_share_mode: *const core::ffi::c_void,
    get_property_value: *const core::ffi::c_void,
    set_property_value: *const core::ffi::c_void,
    set_default_endpoint: unsafe extern "system" fn(
        this: *mut core::ffi::c_void,
        wsz_device_id: PCWSTR,
        role: u32,
    ) -> HRESULT,
    set_endpoint_visibility: *const core::ffi::c_void,
}

#[derive(Clone)]
#[repr(transparent)]
struct IPolicyConfig(windows::core::IUnknown);

unsafe impl Interface for IPolicyConfig {
    type Vtable = IPolicyConfigVtbl;
    const IID: GUID = IID_IPOLICY_CONFIG;
}

pub fn set_default_output_device(device_id: &str) -> bool {
    ensure_com();
    let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let Ok(cfg) = CoCreateInstance::<_, IPolicyConfig>(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL) else {
            return false;
        };
        let vtbl = &*(cfg.0.as_raw() as *const *const IPolicyConfigVtbl).read();
        let pcw = PCWSTR(wide.as_ptr());
        let r1 = (vtbl.set_default_endpoint)(cfg.0.as_raw(), pcw, eConsole.0 as u32);
        let r2 = (vtbl.set_default_endpoint)(cfg.0.as_raw(), pcw, eMultimedia.0 as u32);
        let r3 = (vtbl.set_default_endpoint)(cfg.0.as_raw(), pcw, eCommunications.0 as u32);
        if let Ok(mut output) = OUTPUT.lock() {
            *output = None;
        }
        r1.is_ok() && r2.is_ok() && r3.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(pid: u32, name: &str) -> AppAudioSession {
        AppAudioSession {
            pid,
            name: name.to_string(),
            volume: 1.0,
            muted: false,
            peak: 0.0,
        }
    }

    #[test]
    fn one_wheel_notch_is_four_percent() {
        assert!((volume_after_wheel(0.50, 120) - 0.54).abs() < 1e-6);
        assert!((volume_after_wheel(0.50, -120) - 0.46).abs() < 1e-6);
        assert!((volume_after_wheel(0.50, 360) - 0.62).abs() < 1e-6);
    }

    #[test]
    fn touchpad_scrolling_adds_up_to_one_notch() {
        let volume = (0..12).fold(0.50, |v, _| volume_after_wheel(v, 10));
        assert!((volume - 0.54).abs() < 1e-4, "{volume}");
        assert_eq!(volume_after_wheel(0.50, 0), 0.50);
    }

    #[test]
    fn wheel_stops_at_both_ends() {
        assert_eq!(volume_after_wheel(0.99, 1200), 1.0);
        assert_eq!(volume_after_wheel(0.01, i16::MIN), 0.0);
    }

    #[test]
    fn mixer_order_is_stable_with_system_sounds_last() {
        let mut list = [app(0, "System Sounds"), app(9, "zoom"), app(7, "Game"), app(3, "game")];
        sort_sessions(&mut list);
        assert_eq!(list.each_ref().map(|s| s.pid), [3, 7, 9, 0]);
    }

    #[test]
    fn process_names_survive_missing_processes() {
        assert_eq!(resolve_process_name(0), "System Sounds");
        assert_eq!(resolve_process_name(u32::MAX), format!("App #{}", u32::MAX));
        assert!(!resolve_process_name(std::process::id()).is_empty());
    }

    #[test]
    fn com_works_on_threads_that_never_opened_it() {
        ensure_com();
        let created = std::thread::spawn(|| create_enumerator().is_some());
        assert!(created.join().unwrap());
    }
}
