#![windows_subsystem = "windows"]

mod config;
mod deepseek;
mod history;
mod single_instance;
mod translator;
#[cfg(windows)]
mod tray;
mod window_pin;

use config::AppConfig;
use gpui::{Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions, prelude::*};
use gpui_component::Root;
use translator::{COMPACT_WINDOW_SIZE, NORMAL_WINDOW_SIZE, Translate, Translator};

/// 没有控制台时 panic 信息会直接丢失，改为弹窗展示，方便用户反馈。
#[cfg(windows)]
fn install_panic_dialog() {
    std::panic::set_hook(Box::new(|info| {
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "未知错误".to_string());
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_default();
        let message = format!(
            "程序发生了内部错误，请把以下信息反馈到 GitHub Issues：

{payload}

{location}"
        );

        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(
                hwnd: *mut core::ffi::c_void,
                text: *const u16,
                caption: *const u16,
                utype: u32,
            ) -> i32;
        }
        const MB_ICONERROR: u32 = 0x10;
        const MB_TOPMOST: u32 = 0x40_000;
        let text: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
        let caption: Vec<u16> = "DeepSeek 翻译"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                MB_ICONERROR | MB_TOPMOST,
            );
        }
    }));
}

#[cfg(not(windows))]
fn install_panic_dialog() {}

/// 关闭窗口时缩到系统托盘；托盘菜单「退出」才真正退出。
#[cfg(windows)]
fn setup_tray(window: &mut gpui::Window, cx: &mut gpui::App) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    tray::start(win32.hwnd.get());
    window.on_window_should_close(cx, |_, _| {
        if tray::is_quitting() {
            return true;
        }
        tray::hide_to_tray();
        false
    });
}

fn main() {
    install_panic_dialog();
    if !single_instance::acquire() {
        return;
    }

    let app = gpui_platform::application().with_assets(gpui_kit_assets::AllAssets);

    app.run(move |cx| {
        gpui_component::init(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-enter", Translate, None),
            KeyBinding::new("cmd-enter", Translate, None),
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let config = AppConfig::load();
        let always_on_top = config.always_on_top;
        let window_size = if config.compact {
            COMPACT_WINDOW_SIZE
        } else {
            NORMAL_WINDOW_SIZE
        };
        let bounds = Bounds::centered(None, window_size, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("DeepSeek 翻译".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        let open = cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| Translator::new(config, window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Ok(window) = open.await {
                let _ = window.update(cx, |_, window, cx| {
                    window.set_window_title("DeepSeek 翻译");
                    #[cfg(windows)]
                    setup_tray(window, cx);
                    #[cfg(not(windows))]
                    let _ = cx;
                    if window_pin::SUPPORTED
                        && always_on_top
                        && !window_pin::set_always_on_top(window, true)
                    {
                        eprintln!("恢复窗口置顶失败");
                    }
                });
            }
        })
        .detach();

        cx.activate(true);
    });
}
