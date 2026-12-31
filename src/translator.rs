use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight, MouseButton, Pixels,
    SharedString, Size, Subscription, Task, Window, actions, div, prelude::*, px, relative, size,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IndexPath, Selectable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    label::Label,
    list::ListItem,
    notification::{Notification, NotificationType},
    resizable::{h_resizable, resizable_panel},
    scroll::ScrollableElement,
    select::{Select, SelectEvent, SelectState},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit_assets::IconName;

use crate::{
    config::{AUTO, AppConfig, LANGUAGES, Language, MODELS, language_by_code, language_by_name},
    deepseek::{TranslateEvent, TranslateRequest, spawn_translate},
    history::{History, HistoryEntry, now_millis, preview, relative_time},
    window_pin,
};

actions!(translator, [Translate]);

type LanguageSelect = SelectState<Vec<SharedString>>;

/// 常规模式的窗口内容尺寸。
pub const NORMAL_WINDOW_SIZE: Size<Pixels> = size(px(1040.), px(720.));
/// 简洁模式的窗口内容尺寸。
pub const COMPACT_WINDOW_SIZE: Size<Pixels> = size(px(560.), px(520.));

pub struct Translator {
    config: AppConfig,
    focus_handle: FocusHandle,
    api_key: Entity<InputState>,
    base_url: Entity<InputState>,
    model: Entity<SelectState<Vec<SharedString>>>,
    source_lang: Entity<LanguageSelect>,
    target_lang: Entity<LanguageSelect>,
    source_text: Entity<TextareaState>,
    target_text: Entity<TextareaState>,
    settings_open: bool,
    history: History,
    history_open: bool,
    compact: bool,
    /// 进入简洁模式前的窗口内容尺寸，退出时恢复。
    expanded_window_size: Option<Size<Pixels>>,
    translating: bool,
    /// 翻译中请求的原文快照，成功后连同译文写入历史。
    pending_entry: Option<HistoryEntry>,
    status: String,
    status_is_error: bool,
    task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

fn language_items(include_auto: bool) -> Vec<SharedString> {
    include_auto
        .then_some(AUTO.name)
        .into_iter()
        .chain(LANGUAGES.iter().map(|l| l.name))
        .map(Into::into)
        .collect()
}

fn language_index(code: &str, include_auto: bool) -> usize {
    let name = language_by_code(code).map(|l| l.name);
    language_items(include_auto)
        .iter()
        .position(|item| Some(item.as_ref()) == name)
        .unwrap_or(0)
}

impl Translator {
    pub fn new(config: AppConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let history = History::open_default();
        let history_open = config.history_open;
        let compact = config.compact;

        let api_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .default_value(config.api_key.clone())
                .placeholder("sk-...  填写 DeepSeek API Key")
        });
        let base_url = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.base_url.clone())
                .placeholder("https://api.deepseek.com")
        });
        let model = cx.new(|cx| {
            let index = MODELS.iter().position(|m| *m == config.model).unwrap_or(0);
            SelectState::new(
                MODELS.iter().map(|m| SharedString::from(*m)).collect(),
                Some(IndexPath::new(index)),
                window,
                cx,
            )
        });
        let source_lang = cx.new(|cx| {
            SelectState::new(
                language_items(true),
                Some(IndexPath::new(language_index(&config.source_lang, true))),
                window,
                cx,
            )
        });
        let target_lang = cx.new(|cx| {
            SelectState::new(
                language_items(false),
                Some(IndexPath::new(language_index(&config.target_lang, false))),
                window,
                cx,
            )
        });
        let source_text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("输入或粘贴要翻译的文本…")
                .soft_wrap(true)
        });
        let target_text = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .placeholder("译文会显示在这里")
                .soft_wrap(true);
            state.set_readonly(true, cx);
            state
        });

        let subscriptions = vec![
            cx.subscribe(&api_key, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.config.api_key = this.api_key.read(cx).value().to_string();
                    this.save_config();
                }
            }),
            cx.subscribe(&base_url, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.config.base_url = this.base_url.read(cx).value().to_string();
                    this.save_config();
                }
            }),
            cx.subscribe(
                &model,
                |this, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        this.config.model = value.to_string();
                        this.save_config();
                        if this.translating {
                            this.set_status("模型已切换，下次翻译生效", false, cx);
                        }
                    }
                },
            ),
            cx.subscribe(
                &source_lang,
                |this, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        this.config.source_lang =
                            language_by_name(value).unwrap_or(AUTO).code.to_string();
                        this.save_config();
                        this.on_language_changed(cx);
                    }
                },
            ),
            cx.subscribe(
                &target_lang,
                |this, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        this.config.target_lang = language_by_name(value)
                            .unwrap_or(LANGUAGES[0])
                            .code
                            .to_string();
                        this.save_config();
                        this.on_language_changed(cx);
                    }
                },
            ),
            cx.subscribe_in(
                &source_text,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter {
                        secondary: true, ..
                    } = event
                    {
                        this.translate(window, cx);
                    }
                },
            ),
        ];

        let mut this = Self {
            history,
            history_open,
            compact,
            expanded_window_size: None,
            pending_entry: None,
            config,
            focus_handle: cx.focus_handle(),
            api_key,
            base_url,
            model,
            source_lang,
            target_lang,
            source_text,
            target_text,
            settings_open: false,
            translating: false,
            status: String::new(),
            status_is_error: false,
            task: None,
            _subscriptions: subscriptions,
        };
        this.settings_open = this.config.api_key.trim().is_empty();
        this.source_text
            .update(cx, |state, cx| state.focus(window, cx));
        this
    }

    fn save_config(&self) {
        if let Err(err) = self.config.save() {
            eprintln!("保存配置失败：{err:#}");
        }
    }

    fn set_status(&mut self, message: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        self.status = message.into();
        self.status_is_error = is_error;
        cx.notify();
    }

    fn selected_language(&self, select: &Entity<LanguageSelect>, cx: &App) -> Option<Language> {
        let name = select.read(cx).selected_value().cloned()?;
        language_by_name(&name)
    }

    /// 同时更新两个语言下拉与配置。`set_selected_value` 不保证触发 Confirm 事件，所以配置也一并写入。
    fn apply_languages(
        &mut self,
        source: Language,
        target: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.source_lang.update(cx, |state, cx| {
            state.set_selected_value(&SharedString::from(source.name), window, cx)
        });
        self.target_lang.update(cx, |state, cx| {
            state.set_selected_value(&SharedString::from(target.name), window, cx)
        });
        self.config.source_lang = source.code.to_string();
        self.config.target_lang = target.code.to_string();
        self.save_config();
    }

    fn on_language_changed(&mut self, cx: &mut Context<Self>) {
        if self.translating {
            return;
        }
        let source = self.source_text.read(cx).value().trim().to_string();
        let target = self.target_text.read(cx).value().trim().to_string();
        if !source.is_empty() && !target.is_empty() {
            self.set_status("语言已切换，按 Ctrl+Enter 重新翻译", false, cx);
        }
    }

    fn translate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.translating {
            return;
        }
        let text = self.source_text.read(cx).value().trim().to_string();
        if text.is_empty() {
            self.set_status("请输入要翻译的文本", true, cx);
            self.source_text
                .update(cx, |state, cx| state.focus(window, cx));
            return;
        }
        let api_key = self.config.api_key.trim().to_string();
        if api_key.is_empty() {
            self.settings_open = true;
            self.set_status("请先在设置中填写 DeepSeek API Key", true, cx);
            self.api_key.update(cx, |state, cx| state.focus(window, cx));
            return;
        }
        let base_url = self.config.base_url.trim().to_string();
        if base_url.is_empty() {
            self.settings_open = true;
            self.set_status("请填写接口地址", true, cx);
            return;
        }
        let source = self
            .selected_language(&self.source_lang, cx)
            .unwrap_or(AUTO);
        let target = self
            .selected_language(&self.target_lang, cx)
            .unwrap_or(LANGUAGES[0]);

        self.translating = true;
        self.pending_entry = Some(HistoryEntry {
            id: 0,
            source_lang: source.code.to_string(),
            target_lang: target.code.to_string(),
            model: self.config.model.clone(),
            source_text: text.clone(),
            target_text: String::new(),
        });
        self.set_status("翻译中…", false, cx);
        self.target_text
            .update(cx, |state, cx| state.set_value("", window, cx));

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        spawn_translate(
            TranslateRequest {
                api_key,
                base_url,
                model: self.config.model.clone(),
                text,
                source: source.name.to_string(),
                target: target.name.to_string(),
            },
            tx,
        );

        self.task = Some(cx.spawn(async move |this, cx| {
            let mut outcome = None;
            while let Some(event) = rx.recv().await {
                match event {
                    TranslateEvent::Delta(delta) => {
                        let applied = this.update_in(cx, |this, window, cx| {
                            this.append_translation(&delta, window, cx);
                        });
                        if applied.is_err() {
                            break;
                        }
                    }
                    TranslateEvent::Done {
                        ok,
                        message,
                        elapsed,
                    } => {
                        outcome = Some((ok, message, elapsed));
                        break;
                    }
                }
            }
            let (ok, message, elapsed) =
                outcome.unwrap_or((false, "翻译任务已取消".to_string(), Duration::ZERO));
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_translation(ok, message, elapsed, window, cx);
            });
        }));
        cx.notify();
    }

    fn append_translation(&mut self, delta: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut text = self.target_text.read(cx).value().to_string();
        text.push_str(delta);
        self.target_text
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }

    fn finish_translation(
        &mut self,
        ok: bool,
        message: String,
        elapsed: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.translating = false;
        self.task = None;
        let pending = self.pending_entry.take();
        if ok {
            let text = self.target_text.read(cx).value().trim().to_string();
            if text.is_empty() {
                self.set_status("模型没有返回任何内容", true, cx);
            } else {
                if self.record_history(pending, text, cx) {
                    self.set_status(
                        format!(
                            "完成 · {:.1}s · {}",
                            elapsed.as_secs_f32(),
                            self.config.model
                        ),
                        false,
                        cx,
                    );
                }
            }
        } else {
            self.set_status(message.clone(), true, cx);
            let lower = message.to_lowercase();
            if lower.contains("401") || lower.contains("api key") {
                self.settings_open = true;
                self.api_key.update(cx, |state, cx| state.focus(window, cx));
            }
            window.push_notification(
                Notification::new()
                    .title("翻译失败")
                    .message(message)
                    .with_type(NotificationType::Error),
                cx,
            );
        }
        cx.notify();
    }

    /// 返回是否保存成功；失败时在状态栏提示，译文本身不受影响。
    fn record_history(
        &mut self,
        pending: Option<HistoryEntry>,
        target: String,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut entry) = pending else {
            return true;
        };
        entry.target_text = target;
        match self.history.push(entry) {
            Ok(()) => true,
            Err(err) => {
                eprintln!("保存历史失败：{err:#}");
                self.set_status(format!("完成，但保存历史失败：{err:#}"), true, cx);
                false
            }
        }
    }

    fn toggle_history(&mut self, cx: &mut Context<Self>) {
        self.history_open = !self.history_open;
        self.config.history_open = self.history_open;
        self.save_config();
        // 展开时刷新一次，能看见其他实例在此期间写入的记录
        if self.history_open
            && let Err(err) = self.history.reload()
        {
            self.set_status(format!("读取历史失败：{err:#}"), true, cx);
        }
        cx.notify();
    }

    fn restore_history(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.translating {
            self.set_status("翻译中，无法载入历史记录", true, cx);
            return;
        }
        let Some(entry) = self.history.get(id).cloned() else {
            return;
        };
        let source = language_by_code(&entry.source_lang).unwrap_or(AUTO);
        let target = language_by_code(&entry.target_lang).unwrap_or(LANGUAGES[0]);
        self.apply_languages(source, target, window, cx);
        self.source_text.update(cx, |state, cx| {
            state.set_value(entry.source_text, window, cx)
        });
        self.target_text.update(cx, |state, cx| {
            state.set_value(entry.target_text, window, cx)
        });
        self.set_status("已载入历史记录，可编辑后重新翻译", false, cx);
        cx.notify();
    }

    fn remove_history(&mut self, id: u64, cx: &mut Context<Self>) {
        match self.history.remove(id) {
            Ok(true) => self.set_status("已删除该条历史记录", false, cx),
            Ok(false) => {}
            Err(err) => self.set_status(format!("删除历史失败：{err:#}"), true, cx),
        }
        cx.notify();
    }

    fn clear_history(&mut self, cx: &mut Context<Self>) {
        match self.history.clear() {
            Ok(()) => self.set_status("已清空历史记录", false, cx),
            Err(err) => self.set_status(format!("清空历史失败：{err:#}"), true, cx),
        }
        cx.notify();
    }

    fn toggle_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on_top = !self.config.always_on_top;
        if window_pin::set_always_on_top(window, on_top) {
            self.config.always_on_top = on_top;
            self.save_config();
            self.set_status(
                if on_top {
                    "窗口已置顶"
                } else {
                    "已取消窗口置顶"
                },
                false,
                cx,
            );
        } else {
            self.set_status("窗口置顶设置失败", true, cx);
        }
        cx.notify();
    }

    fn toggle_compact(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.compact {
            self.compact = false;
            window.resize(
                self.expanded_window_size
                    .take()
                    .unwrap_or(NORMAL_WINDOW_SIZE),
            );
            self.set_status("已退出简洁模式", false, cx);
        } else {
            self.compact = true;
            // viewport_size() 与 resize() 都是内容区尺寸（gpui 内部再加边框），存取同一基准
            self.expanded_window_size = Some(window.viewport_size());
            window.resize(COMPACT_WINDOW_SIZE);
            self.set_status("已切换到简洁模式", false, cx);
        }
        self.config.compact = self.compact;
        self.save_config();
        cx.notify();
    }

    fn swap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self
            .selected_language(&self.source_lang, cx)
            .unwrap_or(AUTO);
        let target = self
            .selected_language(&self.target_lang, cx)
            .unwrap_or(LANGUAGES[0]);
        let new_source = target;
        let new_target = if source.code == AUTO.code {
            if target.code == "zh" {
                language_by_code("en").unwrap_or(LANGUAGES[2])
            } else {
                language_by_code("zh").unwrap_or(LANGUAGES[0])
            }
        } else {
            source
        };

        self.apply_languages(new_source, new_target, window, cx);

        if !self.translating {
            let source_text = self.source_text.read(cx).value().to_string();
            let target_text = self.target_text.read(cx).value().to_string();
            self.source_text
                .update(cx, |state, cx| state.set_value(target_text, window, cx));
            self.target_text
                .update(cx, |state, cx| state.set_value(source_text, window, cx));
            self.set_status("已交换语言", false, cx);
        }
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.translating {
            return;
        }
        self.source_text
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.target_text
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.set_status("", false, cx);
        self.source_text
            .update(cx, |state, cx| state.focus(window, cx));
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let text = self.target_text.read(cx).value().trim().to_string();
        if text.is_empty() {
            self.set_status("没有可复制的译文", true, cx);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.set_status("译文已复制到剪贴板", false, cx);
    }

    fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open.toggle();
        cx.notify();
    }

    fn icon_button(
        &self,
        id: &'static str,
        icon: IconName,
        tooltip: &'static str,
        selected: bool,
        on_click: impl Fn(&mut Self, &gpui::ClickEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .icon(icon)
            .ghost()
            .selected(selected)
            .tooltip(tooltip)
            .on_click(cx.listener(on_click))
    }

    fn render_header(
        &self,
        theme: &gpui_component::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .items_center()
            .gap_3()
            .child(
                Icon::new(IconName::Languages)
                    .with_size(gpui_component::Size::Large)
                    .text_color(theme.primary),
            )
            .child(
                v_flex()
                    .child(
                        Label::new("DeepSeek 翻译")
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        Label::new("GPUI 驱动的桌面翻译工具")
                            .text_sm()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .child(div().flex_1())
            .child(self.icon_button(
                "toggle-history",
                IconName::Clock,
                "历史记录",
                self.history_open,
                |this, _, _, cx| this.toggle_history(cx),
                cx,
            ))
            .when(window_pin::SUPPORTED, |this| {
                this.child(self.icon_button(
                    "toggle-pin",
                    IconName::Pin,
                    "窗口置顶",
                    self.config.always_on_top,
                    |this, _, window, cx| this.toggle_pin(window, cx),
                    cx,
                ))
            })
            .child(self.icon_button(
                "toggle-compact",
                IconName::Minimize2,
                "简洁模式",
                false,
                |this, _, window, cx| this.toggle_compact(window, cx),
                cx,
            ))
            .child(self.icon_button(
                "toggle-settings",
                IconName::Settings,
                "设置",
                self.settings_open,
                |this, _, _, cx| this.toggle_settings(cx),
                cx,
            ))
    }

    fn render_compact_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Select::new(&self.source_lang)),
            )
            .child(
                Button::new("swap-compact")
                    .icon(IconName::ArrowLeftRight)
                    .ghost()
                    .tooltip("交换语言与文本")
                    .on_click(cx.listener(|this, _, window, cx| this.swap(window, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Select::new(&self.target_lang)),
            )
            .when(window_pin::SUPPORTED, |this| {
                this.child(self.icon_button(
                    "toggle-pin",
                    IconName::Pin,
                    "窗口置顶",
                    self.config.always_on_top,
                    |this, _, window, cx| this.toggle_pin(window, cx),
                    cx,
                ))
            })
            .child(self.icon_button(
                "toggle-compact",
                IconName::Maximize2,
                "退出简洁模式",
                false,
                |this, _, window, cx| this.toggle_compact(window, cx),
                cx,
            ))
            .child(self.icon_button(
                "toggle-settings",
                IconName::Settings,
                "设置",
                self.settings_open,
                |this, _, _, cx| this.toggle_settings(cx),
                cx,
            ))
    }

    fn render_settings(&self, theme: &gpui_component::Theme) -> impl IntoElement {
        // 同一调用点创建的 Label 共享默认 id，必须显式区分，否则无障碍树节点重复
        let label = |id: &'static str, text: &'static str| {
            Label::new(text).id(id).text_color(theme.muted_foreground)
        };
        let model_row = h_flex()
            .items_center()
            .gap_3()
            .child(label("label-model", "模型").w(px(72.)))
            .child(div().flex_1().child(Select::new(&self.model)));
        let base_url_row = h_flex()
            .items_center()
            .gap_3()
            .child(label("label-base-url", "接口地址").w(px(72.)))
            .child(div().flex_1().child(Input::new(&self.base_url)));
        let rows = if self.compact {
            v_flex()
                .gap_3()
                .child(model_row)
                .child(base_url_row)
                .into_any_element()
        } else {
            h_flex()
                .items_center()
                .gap_3()
                .child(label("label-model", "模型").w(px(72.)))
                .child(div().w(px(220.)).child(Select::new(&self.model)))
                .child(div().flex_1())
                .child(label("label-base-url", "接口地址"))
                .child(div().w(px(360.)).child(Input::new(&self.base_url)))
                .into_any_element()
        };
        v_flex()
            .id("settings")
            .gap_3()
            .p_4()
            .rounded_xl()
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(label("label-api-key", "API Key").w(px(72.)))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.api_key).mask_toggle()),
                    ),
            )
            .child(rows)
            .child(
                Label::new(format!("设置会自动保存到：{}", AppConfig::path().display()))
                    .text_xs()
                    .text_color(theme.muted_foreground),
            )
            .when(
                self.status_is_error && self.config.api_key.trim().is_empty(),
                |this| {
                    this.child(
                        Label::new("尚未配置 API Key，填写后即可开始翻译。")
                            .text_sm()
                            .text_color(theme.danger),
                    )
                },
            )
    }

    fn render_history(
        &self,
        theme: &gpui_component::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entries = &self.history.entries;
        let now = now_millis();
        let mut items = Vec::new();
        for entry in entries {
            items.push(self.render_history_item(entry, now, theme, cx));
        }
        let list = if entries.is_empty() {
            v_flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    Icon::new(IconName::FileClock)
                        .with_size(gpui_component::Size::Large)
                        .text_color(theme.muted_foreground),
                )
                .child(
                    Label::new("暂无历史记录")
                        .text_sm()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    Label::new("翻译成功后会自动保存到这里")
                        .text_xs()
                        .text_color(theme.muted_foreground),
                )
                .into_any_element()
        } else {
            v_flex()
                .id("history-list")
                .flex_1()
                .min_h_0()
                .gap_1()
                .children(items)
                .overflow_y_scrollbar()
                .into_any_element()
        };
        v_flex()
            .size_full()
            .min_w_0()
            .gap_3()
            .pt_6()
            .pb_6()
            .pl_6()
            .pr_3()
            .border_r_1()
            .border_color(theme.sidebar_border)
            .bg(theme.sidebar)
            .text_color(theme.sidebar_foreground)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_baseline()
                            .gap_2()
                            .child(
                                Label::new("历史记录")
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .when(!entries.is_empty(), |this| {
                                this.child(
                                    Label::new(format!("{} 条", entries.len()))
                                        .text_xs()
                                        .text_color(theme.muted_foreground),
                                )
                            }),
                    )
                    .child(
                        Button::new("history-clear")
                            .icon(IconName::Trash)
                            .ghost()
                            .small()
                            .label("清空")
                            .disabled(entries.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.clear_history(cx))),
                    ),
            )
            .child(list)
    }

    fn render_history_item(
        &self,
        entry: &HistoryEntry,
        now: u64,
        theme: &gpui_component::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = entry.id;
        let source_name =
            language_by_code(&entry.source_lang).map_or(entry.source_lang.as_str(), |l| l.name);
        let target_name =
            language_by_code(&entry.target_lang).map_or(entry.target_lang.as_str(), |l| l.name);
        let meta = format!("{} · {source_name} → {target_name}", relative_time(id, now));
        let remove = Rc::new(cx.listener(move |this, _, _, cx| this.remove_history(id, cx)));
        ListItem::new(("history-entry", id))
            .on_click(cx.listener(move |this, _, window, cx| this.restore_history(id, window, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| this.remove_history(id, cx)),
            )
            .tooltip(|window, cx| Tooltip::new("点击回填 · 右键删除").build(window, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .py_1()
                    .child(
                        Label::new(preview(&entry.source_text, 60))
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate(),
                    )
                    .child(
                        Label::new(preview(&entry.target_text, 80))
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .line_clamp(2),
                    )
                    .child(
                        Label::new(meta)
                            .text_xs()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .suffix(move |_, _| {
                let remove = remove.clone();
                Button::new(("history-remove", id))
                    .icon(IconName::X)
                    .ghost()
                    .small()
                    .on_click(move |event, window, cx| remove(event, window, cx))
            })
    }

    fn render_language_bar(
        &self,
        theme: &gpui_component::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .items_center()
            .gap_2()
            .child(
                Label::new("原文")
                    .text_sm()
                    .text_color(theme.muted_foreground),
            )
            .child(div().w(px(180.)).child(Select::new(&self.source_lang)))
            .child(
                Button::new("swap")
                    .icon(IconName::ArrowLeftRight)
                    .outline()
                    .tooltip("交换语言与文本")
                    .on_click(cx.listener(|this, _, window, cx| this.swap(window, cx))),
            )
            .child(
                Label::new("译文")
                    .text_sm()
                    .text_color(theme.muted_foreground),
            )
            .child(div().w(px(180.)).child(Select::new(&self.target_lang)))
            .child(div().flex_1())
            .child(
                Label::new(format!("模型：{}", self.config.model))
                    .text_xs()
                    .text_color(theme.muted_foreground),
            )
    }

    fn render_panes(&self, theme: &gpui_component::Theme, compact: bool) -> impl IntoElement {
        if compact {
            return v_flex()
                .flex_1()
                .min_h_0()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(Textarea::new(&self.source_text).size_full()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(Textarea::new(&self.target_text).size_full().readonly(true)),
                )
                .into_any_element();
        }
        h_flex()
            .flex_1()
            .min_h_0()
            .gap_4()
            .items_stretch()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(Label::new("原文").text_sm().font_weight(FontWeight::MEDIUM))
                            .child(
                                Label::new("Ctrl + Enter 翻译")
                                    .text_xs()
                                    .text_color(theme.muted_foreground),
                            ),
                    )
                    .child(Textarea::new(&self.source_text).h(relative(1.))),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(Label::new("译文").text_sm().font_weight(FontWeight::MEDIUM))
                            .child(
                                Label::new("只读 · 可选中复制")
                                    .text_xs()
                                    .text_color(theme.muted_foreground),
                            ),
                    )
                    .child(
                        Textarea::new(&self.target_text)
                            .h(relative(1.))
                            .readonly(true),
                    ),
            )
            .into_any_element()
    }

    fn render_footer(
        &self,
        theme: &gpui_component::Theme,
        cx: &mut Context<Self>,
        compact: bool,
    ) -> impl IntoElement {
        let status_color = if self.status_is_error {
            theme.danger
        } else if self.translating {
            theme.primary
        } else {
            theme.muted_foreground
        };
        let clear = Button::new("clear")
            .icon(IconName::Trash)
            .ghost()
            .tooltip("清空")
            .disabled(self.translating)
            .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx)));
        let copy = Button::new("copy")
            .icon(IconName::Copy)
            .tooltip("复制译文")
            .on_click(cx.listener(|this, _, _, cx| this.copy(cx)));
        h_flex()
            .items_center()
            .gap_3()
            .child(if compact {
                clear
            } else {
                clear.label("清空")
            })
            .child(
                div()
                    .id("status")
                    .flex_1()
                    .min_w_0()
                    .when(!self.status.is_empty(), |this| {
                        let status = self.status.clone();
                        this.tooltip(move |window, cx| {
                            Tooltip::new(status.clone()).build(window, cx)
                        })
                    })
                    .child(
                        Label::new(self.status.clone())
                            .id("status-label")
                            .text_sm()
                            .text_color(status_color)
                            .whitespace_nowrap()
                            .text_ellipsis(),
                    ),
            )
            .child(if compact {
                copy
            } else {
                copy.label("复制译文")
            })
            .child(
                Button::new("translate")
                    .icon(IconName::Sparkles)
                    .label("翻译")
                    .primary()
                    .loading(self.translating)
                    .disabled(self.translating)
                    .on_click(cx.listener(|this, _, window, cx| this.translate(window, cx))),
            )
    }
}

impl Focusable for Translator {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Translator {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (padding, gap) = if self.compact {
            (px(8.), px(8.))
        } else {
            (px(24.), px(16.))
        };
        let main = v_flex()
            .size_full()
            .min_w_0()
            .gap(gap)
            .p(padding)
            .when(self.compact, |this| this.child(self.render_compact_bar(cx)))
            .when(!self.compact, |this| {
                this.child(self.render_header(&theme, cx))
            })
            .when(self.settings_open, |this| {
                this.child(self.render_settings(&theme))
            })
            .when(self.compact, |this| {
                this.child(self.render_panes(&theme, true))
                    .child(self.render_footer(&theme, cx, true))
            })
            .when(!self.compact, |this| {
                this.child(self.render_language_bar(&theme, cx))
                    .child(self.render_panes(&theme, false))
                    .child(self.render_footer(&theme, cx, false))
            });
        let root = h_flex()
            .key_context("Translator")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &Translate, window, cx| this.translate(window, cx)))
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground);
        if self.compact || !self.history_open {
            return root.child(main).into_any_element();
        }
        root.child(
            h_resizable("main")
                .child(
                    resizable_panel()
                        .size(px(300.))
                        .size_range(px(240.)..px(520.))
                        .child(self.render_history(&theme, cx)),
                )
                .child(resizable_panel().child(main)),
        )
        .into_any_element()
    }
}
