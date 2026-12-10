//! Info sistem: QPC, hak admin, status AC, power plan, RAM, proses teratas.

use windows::core::GUID;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Power::{GetSystemPowerStatus, PowerGetActiveScheme, PowerReadFriendlyName, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub fn qpc_freq() -> f64 {
    let mut f = 0i64;
    let _ = unsafe { QueryPerformanceFrequency(&mut f) };
    f as f64
}

pub fn qpc_now_s(freq: f64) -> f64 {
    let mut c = 0i64;
    let _ = unsafe { QueryPerformanceCounter(&mut c) };
    c as f64 / freq
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut tok = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut ret = 0u32;
        let ok = GetTokenInformation(
            tok,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut core::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret,
        )
        .is_ok();
        let _ = CloseHandle(tok);
        ok && elev.TokenIsElevated != 0
    }
}

/// Some(true) = dicolok, Some(false) = baterai, None = tidak diketahui.
pub fn ac_online() -> Option<bool> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    match s.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// GUID power plan aktif dalam format "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c".
pub fn active_plan_guid() -> Option<GUID> {
    unsafe {
        let mut p: *mut GUID = std::ptr::null_mut();
        if PowerGetActiveScheme(HKEY::default(), &mut p).is_err() || p.is_null() {
            return None;
        }
        let g = *p;
        let _ = LocalFree(HLOCAL(p as *mut core::ffi::c_void));
        Some(g)
    }
}

pub fn guid_string(g: &GUID) -> String {
    format!("{g:?}").to_ascii_lowercase()
}

pub fn plan_name(g: &GUID) -> String {
    unsafe {
        let mut size = 0u32;
        let _ = PowerReadFriendlyName(HKEY::default(), Some(g), None, None, None, &mut size);
        if size == 0 {
            return guid_string(g);
        }
        let mut buf = vec![0u8; size as usize];
        if PowerReadFriendlyName(HKEY::default(), Some(g), None, None, Some(buf.as_mut_ptr()), &mut size).is_err() {
            return guid_string(g);
        }
        let wide: Vec<u16> = buf
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .take_while(|&c| c != 0)
            .collect();
        String::from_utf16_lossy(&wide)
    }
}

/// (terpakai MB, total MB)
pub fn memory_mb() -> (u64, u64) {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_err() {
        return (0, 0);
    }
    ((m.ullTotalPhys - m.ullAvailPhys) / 1_048_576, m.ullTotalPhys / 1_048_576)
}

#[derive(Debug, Clone)]
pub struct HealthSnapshot {
    pub ac_online: Option<bool>,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub ram_avail_mb: u64,
    pub game_mode_enabled: Option<bool>,
    pub active_plan_name: String,
}

/// Baca status Windows Game Mode (`HKCU\Software\Microsoft\GameBar\AutoGameModeEnabled`).
/// Di Windows 11, nilai tidak ada umumnya berarti aktif secara default (`None`).
pub fn game_mode_enabled() -> Option<bool> {
    let subkey: Vec<u16> = "Software\\Microsoft\\GameBar\0".encode_utf16().collect();
    let val_name: Vec<u16> = "AutoGameModeEnabled\0".encode_utf16().collect();
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let st = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::PCWSTR(subkey.as_ptr()),
            windows::core::PCWSTR(val_name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if st.is_ok() {
        Some(data != 0)
    } else {
        None
    }
}

pub fn health_snapshot() -> HealthSnapshot {
    let (ram_used_mb, ram_total_mb) = memory_mb();
    let ram_avail_mb = ram_total_mb.saturating_sub(ram_used_mb);
    let active_plan_name = active_plan_guid()
        .map(|g| plan_name(&g))
        .unwrap_or_else(|| "Unknown".to_string());
    HealthSnapshot {
        ac_online: ac_online(),
        ram_used_mb,
        ram_total_mb,
        ram_avail_mb,
        game_mode_enabled: game_mode_enabled(),
        active_plan_name,
    }
}

/// Enumerate installed Windows power plans as `(guid_lowercase, friendly_name, is_active)`.
pub fn list_power_plans() -> Vec<(String, String, bool)> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(out) = std::process::Command::new("powercfg")
        .arg("/list")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut plans = Vec::new();
    for line in text.lines() {
        // Format: Power Scheme GUID: xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx  (Name) *
        if let Some(rest) = line.split("GUID:").nth(1) {
            let trimmed = rest.trim();
            let mut parts = trimmed.splitn(2, char::is_whitespace);
            let Some(guid) = parts.next() else { continue };
            let rest2 = parts.next().unwrap_or("").trim();
            let active = rest2.ends_with('*');
            let name = rest2
                .trim_end_matches('*')
                .trim()
                .trim_start_matches('(')
                .trim_end_matches(')')
                .trim()
                .to_string();
            if guid.len() == 36 {
                plans.push((guid.to_ascii_lowercase(), if name.is_empty() { guid.to_string() } else { name }, active));
            }
        }
    }
    plans
}

/// Relaunch current executable with UAC elevation (`runas`). Returns true if ShellExecuteW succeeded.
pub fn relaunch_as_admin() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let Ok(exe) = std::env::current_exe() else { return false };
    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let file: Vec<u16> = format!("{}\0", exe.display()).encode_utf16().collect();
    let params: Vec<u16> = "--relaunch\0".encode_utf16().collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    (res.0 as isize) > 32
}

/// Open a local file (e.g. `report.html`) or URL in the default browser/shell.
pub fn open_path_or_url(target: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = format!("{target}\0").encode_utf16().collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

const AUTOSTART_TASK_NAME: &str = "CadenceAutoStart";

fn hide_console(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn is_autostart_enabled() -> bool {
    let mut cmd = std::process::Command::new("schtasks");
    hide_console(&mut cmd);
    cmd.args(["/Query", "/TN", AUTOSTART_TASK_NAME])
        .output()
        .is_ok_and(|o| o.status.success())
}

pub fn set_autostart(enabled: bool) -> anyhow::Result<()> {
    if enabled {
        let exe = std::env::current_exe()?;
        let tr = format!("\"{}\" --minimized", exe.display());
        let mut cmd = std::process::Command::new("schtasks");
        hide_console(&mut cmd);
        let out = cmd
            .args([
                "/Create",
                "/TN",
                AUTOSTART_TASK_NAME,
                "/TR",
                &tr,
                "/SC",
                "ONLOGON",
                "/RL",
                "HIGHEST",
                "/F",
            ])
            .output()?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            anyhow::bail!("schtasks create failed: {}", err.trim());
        }
    } else {
        let mut cmd = std::process::Command::new("schtasks");
        hide_console(&mut cmd);
        let out = cmd
            .args(["/Delete", "/TN", AUTOSTART_TASK_NAME, "/F"])
            .output()?;
        if !out.status.success() && is_autostart_enabled() {
            let err = String::from_utf8_lossy(&out.stderr);
            anyhow::bail!("schtasks delete failed: {}", err.trim());
        }
    }
    Ok(())
}
