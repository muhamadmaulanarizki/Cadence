//! Native Windows System Tray icon (`Shell_NotifyIconW`) running on a dedicated message thread.

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, EnumThreadWindows, GetCursorPos, GetMessageW, GetWindowLongPtrW,
    GetWindowTextW, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
    SetWindowLongPtrW, ShowWindow, TrackPopupMenu, TranslateMessage, GWLP_USERDATA, HWND_MESSAGE,
    IDI_APPLICATION, MF_STRING, MSG, SW_HIDE, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
    WM_USER, WNDCLASSW,
};

const WM_TRAYICON: u32 = WM_USER + 42;
const IDM_SHOW: usize = 1001;
const IDM_QUIT: usize = 1002;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    Quit,
}

struct TrayState {
    tx: mpsc::Sender<TrayCommand>,
    app_hwnd: Arc<AtomicIsize>,
    wake: Box<dyn Fn() + Send>,
}

pub struct TrayIcon {
    hwnd: isize,
    app_hwnd: Arc<AtomicIsize>,
    thread: Option<JoinHandle<()>>,
    rx: mpsc::Receiver<TrayCommand>,
}

/// Find the Cadence top-level window on the current UI thread.
pub fn find_current_thread_window(title: &str) -> isize {
    struct Search<'a> {
        title: &'a str,
        found: isize,
    }
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search<'_>) };
        let mut buf = [0u16; 128];
        let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if len > 0 {
            let text = String::from_utf16_lossy(&buf[..len as usize]);
            if text == search.title {
                search.found = hwnd.0 as isize;
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut s = Search { title, found: 0 };
    let tid = unsafe { GetCurrentThreadId() };
    let _ = unsafe { EnumThreadWindows(tid, Some(enum_cb), LPARAM(&mut s as *mut Search<'_> as isize)) };
    s.found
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

impl TrayIcon {
    pub fn start(wake: impl Fn() + Send + 'static) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel::<Option<isize>>();
        let app_hwnd = Arc::new(AtomicIsize::new(0));
        let app_hwnd_bg = app_hwnd.clone();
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

            let state = Box::new(TrayState {
                tx,
                app_hwnd: app_hwnd_bg,
                wake: Box::new(wake),
            });
            let state_ptr = Box::into_raw(state);
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            }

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
            let tip: Vec<u16> = "Cadence — FPS Stabilizer".encode_utf16().collect();
            let copy_len = tip.len().min(nid.szTip.len() - 1);
            nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            }

            let _ = ready_tx.send(Some(hwnd.0 as isize));

            let mut msg = MSG::default();
            unsafe {
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(state_ptr));
            }
        });

        match ready_rx.recv() {
            Ok(Some(hwnd)) => Some(Self {
                hwnd,
                app_hwnd,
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
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const TrayState;
    match msg {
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
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                    if let Ok(menu) = CreatePopupMenu() {
                        let show_txt: Vec<u16> = "Open Cadence\0".encode_utf16().collect();
                        let quit_txt: Vec<u16> = "Quit\0".encode_utf16().collect();
                        let _ = AppendMenuW(menu, MF_STRING, IDM_SHOW, PCWSTR(show_txt.as_ptr()));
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
                } else if id == IDM_QUIT {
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
