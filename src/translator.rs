use std::time::Duration;

use gpui::{
    App, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight, SharedString,
    Subscription, Task, Window, actions, div, prelude::*, px, relative,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IndexPath, Selectable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    label::Label,
    notification::{Notification, NotificationType},
    select::{Select, SelectEvent, SelectState},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit_assets::IconName;

use crate::{
    config::{AUTO, AppConfig, LANGUAGES, Language, MODELS, language_by_code, language_by_name},
    deepseek::{TranslateEvent, TranslateRequest, spawn_translate},
};

actions!(translator, [Translate]);

type LanguageSelect = SelectState<Vec<SharedString>>;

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
    translating: bool,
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
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = AppConfig::load();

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
        if ok {
            let text = self.target_text.read(cx).value().trim().is_empty();
            if text {
                self.set_status("模型没有返回任何内容", true, cx);
            } else {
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

        self.source_lang.update(cx, |state, cx| {
            state.set_selected_value(&SharedString::from(new_source.name), window, cx)
        });
        self.target_lang.update(cx, |state, cx| {
            state.set_selected_value(&SharedString::from(new_target.name), window, cx)
        });
        self.config.source_lang = new_source.code.to_string();
        self.config.target_lang = new_target.code.to_string();
        self.save_config();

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
            .child(
                Button::new("toggle-settings")
                    .icon(IconName::Settings)
                    .ghost()
                    .selected(self.settings_open)
                    .tooltip("设置")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_settings(cx))),
            )
    }

    fn render_settings(&self, theme: &gpui_component::Theme) -> impl IntoElement {
        // 同一调用点创建的 Label 共享默认 id，必须显式区分，否则无障碍树节点重复
        let label = |id: &'static str, text: &'static str| {
            Label::new(text).id(id).text_color(theme.muted_foreground)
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
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(label("label-model", "模型").w(px(72.)))
                    .child(div().w(px(220.)).child(Select::new(&self.model)))
                    .child(div().flex_1())
                    .child(label("label-base-url", "接口地址"))
                    .child(div().w(px(360.)).child(Input::new(&self.base_url))),
            )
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

    fn render_panes(&self, theme: &gpui_component::Theme) -> impl IntoElement {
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
    }

    fn render_footer(
        &self,
        theme: &gpui_component::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let status_color = if self.status_is_error {
            theme.danger
        } else if self.translating {
            theme.primary
        } else {
            theme.muted_foreground
        };
        h_flex()
            .items_center()
            .gap_3()
            .child(
                Button::new("clear")
                    .icon(IconName::Trash)
                    .ghost()
                    .label("清空")
                    .disabled(self.translating)
                    .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx))),
            )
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
            .child(
                Button::new("copy")
                    .icon(IconName::Copy)
                    .label("复制译文")
                    .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
            )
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
        v_flex()
            .key_context("Translator")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &Translate, window, cx| this.translate(window, cx)))
            .size_full()
            .gap_4()
            .p_6()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.render_header(&theme, cx))
            .when(self.settings_open, |this| {
                this.child(self.render_settings(&theme))
            })
            .child(self.render_language_bar(&theme, cx))
            .child(self.render_panes(&theme))
            .child(self.render_footer(&theme, cx))
    }
}
