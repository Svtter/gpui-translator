//! Windows 系统托盘：关闭窗口时缩到托盘，左键/双击恢复，右键菜单可退出。
#![cfg(windows)]

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    GetCursorPos, GetMessageW, HICON, HWND_MESSAGE, LoadIconW, MF_STRING, MSG, PostMessageW,
    RegisterClassExW, SW_HIDE, SW_SHOW, SetForegroundWindow, ShowWindow, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND,
    WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSEXW,
};
use windows::core::{PCWSTR, w};

const TRAY_MESSAGE: u32 = WM_APP + 1;
const MENU_SHOW: usize = 1;
const MENU_QUIT: usize = 2;

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static QUITTING: AtomicBool = AtomicBool::new(false);
static HINT_SHOWN: AtomicBool = AtomicBool::new(false);
static TRAY_THREAD: OnceLock<std::thread::JoinHandle<()>> = OnceLock::new();

pub fn is_quitting() -> bool {
    QUITTING.load(Ordering::SeqCst)
}

/// 启动托盘图标。`main_hwnd` 是 GPUI 主窗口句柄。
pub fn start(main_hwnd: isize) {
    MAIN_HWND.store(main_hwnd, Ordering::SeqCst);
    let _ = TRAY_THREAD.set(std::thread::spawn(run_tray_thread));
}

fn main_hwnd() -> HWND {
    HWND(std::ptr::without_provenance_mut(
        MAIN_HWND.load(Ordering::SeqCst) as usize,
    ))
}

/// 隐藏主窗口并缩到托盘（首次给出气泡提示）。
pub fn hide_to_tray() {
    unsafe {
        let _ = ShowWindow(main_hwnd(), SW_HIDE);
        if !HINT_SHOWN.swap(true, Ordering::SeqCst) {
            let tray = HWND(std::ptr::without_provenance_mut(
                TRAY_HWND.load(Ordering::SeqCst) as usize,
            ));
            let mut data = icon_data(tray);
            data.uFlags = NIF_INFO;
            data.szInfoTitle = wide::<64>("DeepSeek 翻译");
            data.szInfo = wide::<256>("程序已缩到托盘。双击托盘图标恢复窗口，右键可退出。");
            data.dwInfoFlags = NIIF_INFO;
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }
}

static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);

fn wide<const N: usize>(s: &str) -> [u16; N] {
    let mut buf = [0u16; N];
    for (i, c) in s.encode_utf16().take(N - 1).enumerate() {
        buf[i] = c;
    }
    buf
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY_MESSAGE,
        hIcon: HICON::default(),
        ..Default::default()
    };
    data.szTip = wide::<128>("DeepSeek 翻译");
    unsafe {
        // MAKEINTRESOURCE(1)：build.rs 嵌入的图标资源 ID 为 1，与 gpui 的窗口图标一致
        #[allow(clippy::manual_dangling_ptr)]
        if let Ok(module) = GetModuleHandleW(None)
            && let Ok(icon) = LoadIconW(Some(module.into()), PCWSTR(1usize as *const u16))
        {
            data.hIcon = icon;
        }
    }
    data
}

fn show_main() {
    unsafe {
        let _ = ShowWindow(main_hwnd(), SW_SHOW);
        let _ = SetForegroundWindow(main_hwnd());
    }
}

fn quit() {
    QUITTING.store(true, Ordering::SeqCst);
    unsafe {
        let _ = PostMessageW(Some(main_hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        TRAY_MESSAGE => {
            match lparam.0 as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => show_main(),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            match wparam.0 & 0xffff {
                MENU_SHOW => show_main(),
                MENU_QUIT => quit(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd));
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, MENU_SHOW, w!("显示窗口"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("退出"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // 菜单需要前台窗口才能在点击外部时关闭
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
    }
}

fn run_tray_thread() {
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(tray_wndproc),
            hInstance: module.into(),
            lpszClassName: w!("GpuiTranslatorTrayWindow"),
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            eprintln!(
                "tray: RegisterClassExW failed: {}",
                std::io::Error::last_os_error()
            );
            return;
        }
        let hwnd = match CreateWindowExW(
            Default::default(),
            w!("GpuiTranslatorTrayWindow"),
            w!("GpuiTranslatorTray"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module.into()),
            None,
        ) {
            Ok(hwnd) => hwnd,
            Err(err) => {
                eprintln!("tray: CreateWindowExW failed: {err}");
                return;
            }
        };
        TRAY_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
        let _ = Shell_NotifyIconW(NIM_ADD, &icon_data(hwnd));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, Some(HWND::default()), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
