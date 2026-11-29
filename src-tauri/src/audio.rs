use std::collections::HashMap;

use serde::Serialize;
use windows::core::{Interface, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, RPC_E_CHANGED_MODE};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateExpired, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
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

fn ensure_com() {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            // Best effort; callers handle COM errors gracefully
        }
    }
}

fn create_enumerator() -> Option<IMMDeviceEnumerator> {
    ensure_com();
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() }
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

pub fn poll_audio_snapshot_lite() -> AudioSnapshot {
    let Some(enumerator) = create_enumerator() else {
        return AudioSnapshot {
            master_volume: 1.0,
            master_muted: false,
            master_peak: 0.0,
            devices: Vec::new(),
            app_sessions: Vec::new(),
        };
    };

    unsafe {
        let default_dev = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok();
        let (master_volume, master_muted, master_peak) = if let Some(ref dev) = default_dev {
            let ep_vol: Option<IAudioEndpointVolume> = dev.Activate(CLSCTX_ALL, None).ok();
            let vol = ep_vol
                .as_ref()
                .and_then(|v| v.GetMasterVolumeLevelScalar().ok())
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let muted = ep_vol
                .as_ref()
                .and_then(|v| v.GetMute().ok())
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let meter: Option<IAudioMeterInformation> = dev.Activate(CLSCTX_ALL, None).ok();
            let peak = meter
                .as_ref()
                .and_then(|m| m.GetPeakValue().ok())
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            (vol, muted, peak)
        } else {
            (1.0, false, 0.0)
        };

        AudioSnapshot {
            master_volume,
            master_muted,
            master_peak,
            devices: Vec::new(),
            app_sessions: Vec::new(),
        }
    }
}

pub fn poll_audio_snapshot() -> AudioSnapshot {
    let Some(enumerator) = create_enumerator() else {
        return AudioSnapshot {
            master_volume: 1.0,
            master_muted: false,
            master_peak: 0.0,
            devices: Vec::new(),
            app_sessions: Vec::new(),
        };
    };

    unsafe {
        let default_dev = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok();
        let default_id = default_dev.as_ref().map(read_device_id).unwrap_or_default();

        let (master_volume, master_muted, master_peak) = if let Some(ref dev) = default_dev {
            let ep_vol: Option<IAudioEndpointVolume> = dev.Activate(CLSCTX_ALL, None).ok();
            let vol = ep_vol
                .as_ref()
                .and_then(|v| v.GetMasterVolumeLevelScalar().ok())
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let muted = ep_vol
                .as_ref()
                .and_then(|v| v.GetMute().ok())
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let meter: Option<IAudioMeterInformation> = dev.Activate(CLSCTX_ALL, None).ok();
            let peak = meter
                .as_ref()
                .and_then(|m| m.GetPeakValue().ok())
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            (vol, muted, peak)
        } else {
            (1.0, false, 0.0)
        };

        // Enumerate active output devices
        let mut devices = Vec::new();
        if let Ok(col) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
            let count = col.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(dev) = col.Item(i) {
                    let id = read_device_id(&dev);
                    if id.is_empty() {
                        continue;
                    }
                    let name = read_device_name(&dev);
                    devices.push(AudioDeviceInfo {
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
                        let pid = ctrl2.GetProcessId().unwrap_or(0);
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

        let mut app_sessions: Vec<AppAudioSession> = by_pid.into_values().collect();
        app_sessions.sort_by(|a, b| {
            // Active audio first, then System Sounds last, then alphabetical
            (a.pid == 0)
                .cmp(&(b.pid == 0))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        AudioSnapshot {
            master_volume,
            master_muted,
            master_peak,
            devices,
            app_sessions,
        }
    }
}

pub fn set_master_volume(volume: f32) -> bool {
    let Some(enumerator) = create_enumerator() else {
        return false;
    };
    unsafe {
        let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(ep_vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return false;
        };
        ep_vol
            .SetMasterVolumeLevelScalar(volume.clamp(0.0, 1.0), std::ptr::null())
            .is_ok()
    }
}

pub fn set_master_mute(muted: bool) -> bool {
    let Some(enumerator) = create_enumerator() else {
        return false;
    };
    unsafe {
        let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(ep_vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return false;
        };
        ep_vol.SetMute(muted, std::ptr::null()).is_ok()
    }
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
        r1.is_ok() && r2.is_ok() && r3.is_ok()
    }
}
