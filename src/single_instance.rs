//! 单实例保护。关闭窗口只是缩到托盘，再启动一个就是第二个实例；而每个实例都把整份历史
//! 放在内存里并整体重写文件，两个实例会互相覆盖。已有实例时把它拉到前台，当前进程退出。

/// 尝试成为唯一实例。返回 false 表示已有实例在运行（已尝试拉到前台），调用方应直接退出。
#[cfg(windows)]
pub fn acquire() -> bool {
    use windows::Win32::Foundation::ERROR_ALREADY_EXISTS;
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::w;

    let mutex = unsafe { CreateMutexW(None, true, w!("gpui-translator-single-instance")) };
    match mutex {
        Ok(_handle) => {
            // HANDLE 是 Copy 且不实现 Drop，互斥量句柄随进程存活；这里只需读一次 GetLastError
            let already_exists =
                unsafe { windows::Win32::Foundation::GetLastError() } == ERROR_ALREADY_EXISTS;
            if already_exists {
                bring_existing_to_front();
                return false;
            }
            true
        }
        Err(err) => {
            eprintln!("单实例检查失败，继续启动：{err}");
            true
        }
    }
}

#[cfg(windows)]
fn bring_existing_to_front() {
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    use windows::core::w;

    unsafe {
        // 主实例可能还在初始化窗口，短暂重试；始终找不到也只能退出，互斥量已表明它在运行
        for _ in 0..10 {
            if let Ok(hwnd) = FindWindowW(None, w!("DeepSeek 翻译")) {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    }
}

#[cfg(not(windows))]
pub fn acquire() -> bool {
    true
}
