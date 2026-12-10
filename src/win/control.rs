//! Implementasi Windows untuk `SystemControl`. Hanya API terdokumentasi:
//! SetPriorityClass, SetProcessInformation(ProcessPowerThrottling) = "Efficiency mode" di Task Manager,
//! PowerSetActiveScheme, dan NtSetTimerResolution (hanya untuk proses stabil sendiri).

use super::system;
use crate::apply::SystemControl;
use anyhow::{bail, Result};
use std::cell::RefCell;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use windows::core::GUID;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Power::PowerSetActiveScheme;
use windows::Win32::System::Registry::HKEY;
use windows::Win32::System::Threading::{
    GetPriorityClass, OpenProcess, ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
    PROCESS_CREATION_FLAGS, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
};

#[cfg_attr(windows, link(name = "ntdll"))]
extern "system" {
    fn NtSetTimerResolution(desired: u32, set: u8, current: *mut u32) -> i32;
    fn NtSetInformationProcess(
        process_handle: HANDLE,
        process_information_class: u32,
        process_information: *const core::ffi::c_void,
        process_information_length: u32,
    ) -> i32;
}

const PROCESS_IO_PRIORITY: u32 = 33;
const IO_PRIORITY_VERY_LOW: u32 = 0;
const IO_PRIORITY_NORMAL: u32 = 2;
const MEMORY_PRIORITY_LOW: u32 = 2;
const MEMORY_PRIORITY_NORMAL: u32 = 5;

#[repr(C)]
struct MemoryPriorityInfo {
    memory_priority: u32,
}

/// Handle proses yang otomatis ditutup.
struct Proc(HANDLE);

impl Proc {
    fn open(pid: u32) -> Result<Self> {
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION, false, pid)? };
        Ok(Self(h))
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub struct WinControl {
    timer_set: bool,
    sys: RefCell<System>,
}

impl Default for WinControl {
    fn default() -> Self {
        Self::new()
    }
}

impl WinControl {
    pub fn new() -> Self {
        Self {
            timer_set: false,
            sys: RefCell::new(System::new()),
        }
    }
}

impl SystemControl for WinControl {
    fn list_processes(&self) -> Vec<(u32, String)> {
        let mut s = self.sys.borrow_mut();
        s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::new());
        s.processes()
            .iter()
            .map(|(pid, p)| (pid.as_u32(), p.name().to_string_lossy().to_ascii_lowercase()))
            .collect()
    }

    fn get_priority(&self, pid: u32) -> Result<u32> {
        let p = Proc::open(pid)?;
        let c = unsafe { GetPriorityClass(p.0) };
        if c == 0 {
            bail!("GetPriorityClass gagal untuk PID {pid}");
        }
        Ok(c)
    }

    fn set_priority(&mut self, pid: u32, class: u32) -> Result<()> {
        let p = Proc::open(pid)?;
        unsafe { SetPriorityClass(p.0, PROCESS_CREATION_FLAGS(class))? };
        Ok(())
    }

    fn set_ecoqos(&mut self, pid: u32, on: bool) -> Result<()> {
        let p = Proc::open(pid)?;
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            // on: EcoQoS dinyalakan. off: ControlMask 0 = kembali dikelola sistem (default Windows).
            ControlMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
            StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
        };
        unsafe {
            SetProcessInformation(
                p.0,
                ProcessPowerThrottling,
                &state as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )?
        };
        // Best-effort turunkan / pulihkan Memory Priority & I/O Priority agar tidak mengganggu asset streaming game.
        let mem_info = MemoryPriorityInfo {
            memory_priority: if on { MEMORY_PRIORITY_LOW } else { MEMORY_PRIORITY_NORMAL },
        };
        let _ = unsafe {
            SetProcessInformation(
                p.0,
                windows::Win32::System::Threading::ProcessMemoryPriority,
                &mem_info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<MemoryPriorityInfo>() as u32,
            )
        };
        let io_prio = if on { IO_PRIORITY_VERY_LOW } else { IO_PRIORITY_NORMAL };
        let _ = unsafe {
            NtSetInformationProcess(
                p.0,
                PROCESS_IO_PRIORITY,
                &io_prio as *const u32 as *const core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
        Ok(())
    }

    fn active_plan(&self) -> Result<String> {
        match system::active_plan_guid() {
            Some(g) => Ok(system::guid_string(&g)),
            None => bail!("tidak bisa membaca power plan aktif"),
        }
    }

    fn set_plan(&mut self, guid: &str) -> Result<()> {
        let g = GUID::from(guid);
        let r = unsafe { PowerSetActiveScheme(HKEY::default(), Some(&g)) };
        if r.is_err() {
            bail!("PowerSetActiveScheme gagal ({:?}). Plan {guid} mungkin tidak ada di sistem ini (cek `powercfg /list`).", r);
        }
        Ok(())
    }

    fn set_timer(&mut self, ms: Option<f32>) -> Result<()> {
        let mut current = 0u32;
        let st = match ms {
            Some(ms) => {
                self.timer_set = true;
                unsafe { NtSetTimerResolution((ms * 10_000.0) as u32, 1, &mut current) }
            }
            None if self.timer_set => {
                self.timer_set = false;
                unsafe { NtSetTimerResolution(0, 0, &mut current) }
            }
            // Request timer milik proses lama otomatis lepas saat prosesnya keluar.
            None => 0,
        };
        if st < 0 {
            bail!("NtSetTimerResolution gagal: 0x{st:08x}");
        }
        Ok(())
    }
}
