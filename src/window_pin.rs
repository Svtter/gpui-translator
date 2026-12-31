//! 窗口置顶。gpui 0.3 没有暴露 always-on-top，Windows 下直接调用 Win32 `SetWindowPos`。

use gpui::Window;

/// 当前平台是否支持窗口置顶。
pub const SUPPORTED: bool = cfg!(windows);

/// 设置窗口是否始终位于其他窗口之上，返回是否成功。
#[cfg(windows)]
pub fn set_always_on_top(window: &Window, on_top: bool) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };

    // Window 上还有一个同名固有方法返回 AnyWindowHandle，这里显式走 trait 拿原生句柄。
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return false;
    };
    let hwnd = HWND(std::ptr::without_provenance_mut(win32.hwnd.get() as usize));
    let after = if on_top { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe {
        SetWindowPos(
            hwnd,
            Some(after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
        .is_ok()
    }
}

#[cfg(not(windows))]
pub fn set_always_on_top(_window: &Window, _on_top: bool) -> bool {
    false
}
