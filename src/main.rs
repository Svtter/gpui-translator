mod config;
mod deepseek;
mod translator;

use gpui::{
    Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};
use gpui_component::Root;
use translator::{Translate, Translator};

fn main() {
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

        let bounds = Bounds::centered(None, size(px(1040.), px(720.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("DeepSeek 翻译".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        let open = cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| Translator::new(window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Ok(window) = open.await {
                let _ = window.update(cx, |_, window, _| window.set_window_title("DeepSeek 翻译"));
            }
        })
        .detach();

        cx.activate(true);
    });
}
