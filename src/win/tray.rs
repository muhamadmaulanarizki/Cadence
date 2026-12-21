//! Native Windows System Tray icon (`Shell_NotifyIconW`) running on a dedicated message thread.

use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE, HINSTANCE,
    HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, EnumThreadWindows, GetCursorPos, GetMessageW, GetWindow, GetWindowLongPtrW,
    GetWindowRect, KillTimer, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, ShowWindow,
    TrackPopupMenu, TranslateMessage, GWLP_USERDATA, GW_OWNER, HWND_MESSAGE, IDI_APPLICATION,
    MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, SW_HIDE, SW_RESTORE, SW_SHOW,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_HOTKEY,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER, WM_USER, WNDCLASSW,
};

#[cfg_attr(windows, link(name = "user32"))]
extern "system" {
    fn RegisterHotKey(h_wnd: HWND, id: i32, fs_modifiers: u32, vk: u32) -> i32;
    fn UnregisterHotKey(h_wnd: HWND, id: i32) -> i32;
}

const WM_TRAYICON: u32 = WM_USER + 42;
const WM_UPDATE_TIP: u32 = WM_USER + 43;
const IDM_SHOW: usize = 1001;
const IDM_QUIT: usize = 1002;
const IDM_TOGGLE_AUTO: usize = 1003;
const IDM_STOP_STABILIZE: usize = 1004;
const IDM_TOGGLE_RECORD: usize = 1005;
const TIMER_WAKE_CHECK: usize = 1;
const HOTKEY_TOGGLE_RECORD: i32 = 1;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_NOREPEAT: u32 = 0x4000;
const VK_R: u32 = 0x52;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    ToggleAuto,
    StopStabilize,
    ToggleRecord,
    Quit,
}

#[derive(Debug, Clone)]
pub struct TrayStatus {
    pub tooltip: String,
    pub status_line: String,
    pub is_stabilizing: bool,
    pub is_recording: bool,
    pub auto_stabilize: bool,
}

impl Default for TrayStatus {
    fn default() -> Self {
        Self {
            tooltip: "Cadence — FPS Stabilizer".to_string(),
            status_line: "Status: Idle".to_string(),
            is_stabilizing: false,
            is_recording: false,
            auto_stabilize: false,
        }
    }
}

struct TrayState {
    tx: mpsc::Sender<TrayCommand>,
    app_hwnd: Arc<AtomicIsize>,
    status: Arc<Mutex<TrayStatus>>,
    nid: NOTIFYICONDATAW,
    wm_taskbar_created: u32,
    wake: Box<dyn Fn() + Send>,
}

pub struct TrayIcon {
    hwnd: isize,
    app_hwnd: Arc<AtomicIsize>,
    status: Arc<Mutex<TrayStatus>>,
    thread: Option<JoinHandle<()>>,
    rx: mpsc::Receiver<TrayCommand>,
}

/// Guard holding a Windows named mutex so only one `Cadence.exe` instance runs at a time.
pub struct SingleInstance(HANDLE);

impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn wake_flag_path() -> PathBuf {
    std::env::temp_dir().join("cadence_wake.flag")
}

/// Try to acquire the single-instance mutex. If `wait_for_relaunch` is true (during UAC relaunch),
/// wait briefly for the previous process to exit before giving up.
pub fn acquire_single_instance(wait_for_relaunch: bool) -> Option<SingleInstance> {
    let name: Vec<u16> = "Local\\CadenceAppSingleInstance\0".encode_utf16().collect();
    let attempts = if wait_for_relaunch { 25 } else { 1 };
    for i in 0..attempts {
        let h = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) };
        match h {
            Ok(handle) => {
                let err = unsafe { GetLastError() };
                if err == ERROR_ALREADY_EXISTS {
                    unsafe {
                        let _ = CloseHandle(handle);
                    }
                } else {
                    let _ = std::fs::remove_file(wake_flag_path());
                    return Some(SingleInstance(handle));
                }
            }
            Err(e) => {
                // ERROR_ACCESS_DENIED happens when an elevated instance already owns the mutex.
                if e.code() != ERROR_ACCESS_DENIED.to_hresult() {
                    return None;
                }
            }
        }
        if i + 1 < attempts {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    None
}

/// Signal an already-running Cadence instance (even if elevated) to restore and focus its window.
pub fn signal_existing_instance() {
    let _ = std::fs::write(wake_flag_path(), b"1");
}

/// Find the Cadence top-level viewport window on the current UI thread.
/// Matches an unowned window with viewport-sized bounds (>= 300x300) so it succeeds on frame 1
/// even before `eframe` makes the window visible or if `GetWindowTextW` is empty.
pub fn find_current_thread_window(_title: &str) -> isize {
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok() {
            return BOOL(1);
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w >= 300 && h >= 300 {
                let found = unsafe { &mut *(lparam.0 as *mut isize) };
                *found = hwnd.0 as isize;
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut found: isize = 0;
    let tid = unsafe { GetCurrentThreadId() };
    let _ = unsafe { EnumThreadWindows(tid, Some(enum_cb), LPARAM(&mut found as *mut isize as isize)) };
    found
}

pub fn is_window_visible(hwnd_raw: isize) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) }.as_bool()
}

pub fn hide_window(hwnd_raw: isize) {
    if hwnd_raw != 0 {
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn show_window(hwnd_raw: isize) {
    if hwnd_raw != 0 {
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn set_nid_tip(nid: &mut NOTIFYICONDATAW, tip: &str) {
    nid.szTip.fill(0);
    let wide: Vec<u16> = tip.encode_utf16().collect();
    let copy_len = wide.len().min(nid.szTip.len() - 1);
    nid.szTip[..copy_len].copy_from_slice(&wide[..copy_len]);
}

impl TrayIcon {
    pub fn start(wake: impl Fn() + Send + 'static) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel::<Option<isize>>();
        let app_hwnd = Arc::new(AtomicIsize::new(0));
        let app_hwnd_bg = app_hwnd.clone();
        let status = Arc::new(Mutex::new(TrayStatus::default()));
        let status_bg = status.clone();
        let thread = std::thread::spawn(move || {
            let class_name: Vec<u16> = "CadenceTrayClass\0".encode_utf16().collect();
            let hinst: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap_or_default() }.into();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(tray_wnd_proc),
                hInstance: hinst,
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            unsafe {
                RegisterClassW(&wc);
            }
            let hwnd = unsafe {
                CreateWindowExW(
                    Default::default(),
                    PCWSTR(class_name.as_ptr()),
                    PCWSTR(class_name.as_ptr()),
                    Default::default(),
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    None,
                    hinst,
                    None,
                )
            };
            let Ok(hwnd) = hwnd else {
                let _ = ready_tx.send(None);
                return;
            };

            let tb_msg_name: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
            let wm_taskbar_created = unsafe { RegisterWindowMessageW(PCWSTR(tb_msg_name.as_ptr())) };

            // MAKEINTRESOURCEW(1) matches the `1 ICON` resource embedded by build.rs.
            let hicon = unsafe { LoadIconW(hinst, PCWSTR(std::ptr::without_provenance(1))) }
                .or_else(|_| unsafe { LoadIconW(None, IDI_APPLICATION) })
                .unwrap_or_default();

            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_TRAYICON,
                hIcon: hicon,
                ..Default::default()
            };
            set_nid_tip(&mut nid, "Cadence — FPS Stabilizer");
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            }

            let state = Box::new(TrayState {
                tx,
                app_hwnd: app_hwnd_bg,
                status: status_bg,
                nid,
                wm_taskbar_created,
                wake: Box::new(wake),
            });
            let state_ptr = Box::into_raw(state);
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            }

            let _ = ready_tx.send(Some(hwnd.0 as isize));
            unsafe {
                let _ = SetTimer(hwnd, TIMER_WAKE_CHECK, 300, None);
                let _ = RegisterHotKey(
                    hwnd,
                    HOTKEY_TOGGLE_RECORD,
                    MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
                    VK_R,
                );
            }

            let mut msg = MSG::default();
            unsafe {
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_RECORD);
                let _ = KillTimer(hwnd, TIMER_WAKE_CHECK);
                let st = &*state_ptr;
                let _ = Shell_NotifyIconW(NIM_DELETE, &st.nid);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(state_ptr));
            }
        });

        match ready_rx.recv() {
            Ok(Some(hwnd)) => Some(Self {
                hwnd,
                app_hwnd,
                status,
                thread: Some(thread),
                rx,
            }),
            _ => {
                let _ = thread.join();
                None
            }
        }
    }

    pub fn set_app_hwnd(&self, hwnd: isize) {
        if hwnd != 0 {
            self.app_hwnd.store(hwnd, Ordering::SeqCst);
        }
    }

    pub fn set_status(&self, new_status: TrayStatus) {
        let changed = if let Ok(mut guard) = self.status.lock() {
            let diff = guard.tooltip != new_status.tooltip;
            *guard = new_status;
            diff
        } else {
            false
        };
        if changed && self.hwnd != 0 {
            let hwnd = HWND(self.hwnd as *mut core::ffi::c_void);
            unsafe {
                let _ = PostMessageW(hwnd, WM_UPDATE_TIP, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn poll(&self) -> Vec<TrayCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = self.rx.try_recv() {
            out.push(cmd);
        }
        out
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        if self.hwnd != 0 {
            let hwnd = HWND(self.hwnd as *mut core::ffi::c_void);
            unsafe {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayState;
    if !ptr.is_null() {
        let state = unsafe { &mut *ptr };
        if state.wm_taskbar_created != 0 && msg == state.wm_taskbar_created {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &state.nid);
            }
            return LRESULT(0);
        }
    }
    match msg {
        WM_UPDATE_TIP => {
            if !ptr.is_null() {
                let state = unsafe { &mut *ptr };
                if let Ok(st) = state.status.lock() {
                    set_nid_tip(&mut state.nid, &st.tooltip);
                }
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &state.nid);
                }
            }
            LRESULT(0)
        }
        WM_TRAYICON => {
            let event = (lparam.0 as u32) & 0xFFFF;
            if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                if !ptr.is_null() {
                    let state = unsafe { &*ptr };
                    show_window(state.app_hwnd.load(Ordering::SeqCst));
                    let _ = state.tx.send(TrayCommand::Show);
                    (state.wake)();
                }
            } else if event == WM_RBUTTONUP {
                let mut pt = POINT::default();
                let cur_status = if !ptr.is_null() {
                    let state = unsafe { &*ptr };
                    state.status.lock().map(|g| g.clone()).unwrap_or_default()
                } else {
                    TrayStatus::default()
                };
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                    if let Ok(menu) = CreatePopupMenu() {
                        let status_txt: Vec<u16> = format!("{}\0", cur_status.status_line).encode_utf16().collect();
                        let show_txt: Vec<u16> = "Open Cadence\0".encode_utf16().collect();
                        let rec_lbl = if cur_status.is_recording {
                            "Stop Recording (Ctrl+Shift+R)\0"
                        } else {
                            "Record FPS (Ctrl+Shift+R)\0"
                        };
                        let rec_txt: Vec<u16> = rec_lbl.encode_utf16().collect();
                        let stop_txt: Vec<u16> = "Stop & Revert\0".encode_utf16().collect();
                        let auto_txt: Vec<u16> = "Auto-Stabilize\0".encode_utf16().collect();
                        let quit_txt: Vec<u16> = "Quit\0".encode_utf16().collect();

                        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(status_txt.as_ptr()));
                        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                        let _ = AppendMenuW(menu, MF_STRING, IDM_SHOW, PCWSTR(show_txt.as_ptr()));
                        let _ = AppendMenuW(menu, MF_STRING, IDM_TOGGLE_RECORD, PCWSTR(rec_txt.as_ptr()));
                        if cur_status.is_stabilizing {
                            let _ = AppendMenuW(menu, MF_STRING, IDM_STOP_STABILIZE, PCWSTR(stop_txt.as_ptr()));
                        }
                        let auto_flags = if cur_status.auto_stabilize {
                            MF_STRING | MF_CHECKED
                        } else {
                            MF_STRING
                        };
                        let _ = AppendMenuW(menu, auto_flags, IDM_TOGGLE_AUTO, PCWSTR(auto_txt.as_ptr()));
                        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                        let _ = AppendMenuW(menu, MF_STRING, IDM_QUIT, PCWSTR(quit_txt.as_ptr()));

                        let _ = SetForegroundWindow(hwnd);
                        let _ = TrackPopupMenu(
                            menu,
                            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                            pt.x,
                            pt.y,
                            0,
                            hwnd,
                            None,
                        );
                        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
                        let _ = DestroyMenu(menu);
                    }
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            if !ptr.is_null() {
                let state = unsafe { &*ptr };
                let target_hwnd = state.app_hwnd.load(Ordering::SeqCst);
                if id == IDM_SHOW {
                    show_window(target_hwnd);
                    let _ = state.tx.send(TrayCommand::Show);
                    (state.wake)();
                } else if id == IDM_TOGGLE_AUTO {
                    let _ = state.tx.send(TrayCommand::ToggleAuto);
                    (state.wake)();
                } else if id == IDM_TOGGLE_RECORD {
                    let _ = state.tx.send(TrayCommand::ToggleRecord);
                    (state.wake)();
                } else if id == IDM_STOP_STABILIZE {
                    let _ = state.tx.send(TrayCommand::StopStabilize);
                    (state.wake)();
                } else if id == IDM_QUIT {
                    // Unhide first so eframe/winit runs paint/CloseRequested immediately even if minimized to tray.
                    show_window(target_hwnd);
                    let _ = state.tx.send(TrayCommand::Quit);
                    if target_hwnd != 0 {
                        let h = HWND(target_hwnd as *mut core::ffi::c_void);
                        unsafe {
                            let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    (state.wake)();
                }
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 == HOTKEY_TOGGLE_RECORD as usize && !ptr.is_null() {
                let state = unsafe { &*ptr };
                let _ = state.tx.send(TrayCommand::ToggleRecord);
                (state.wake)();
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_WAKE_CHECK && !ptr.is_null() {
                let flag = wake_flag_path();
                if flag.exists() {
                    let _ = std::fs::remove_file(&flag);
                    let state = unsafe { &*ptr };
                    show_window(state.app_hwnd.load(Ordering::SeqCst));
                    let _ = state.tx.send(TrayCommand::Show);
                    (state.wake)();
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_starts_and_drops_cleanly() {
        let t = TrayIcon::start(|| {});
        assert!(t.is_some());
        drop(t);
    }
}
