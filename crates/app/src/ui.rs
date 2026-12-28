//! GPUI native desktop UI for 3suRfing.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;

use core_auth::teacher::AuthMode;
use core_auth::watchdog::SessionState;
use gpui::{
    App, Context, FocusHandle, Focusable, KeyDownEvent, Render, SharedString, Window, div,
    prelude::*, rgb,
};
use tokio::sync::mpsc;
use tray_icon::menu::MenuEvent;

use crate::backend::{AppCommand, BackendHandle, ConnectRequest, UiUpdate};
use crate::platform::{self, AppConfig};

const MAX_LOG_LINES: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Login,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveField {
    Username,
    Password,
    EsurfingUrl,
    WlanAcIp,
    WlanUserIp,
}

pub struct MainView {
    tab: Tab,
    active_field: ActiveField,
    focus_handle: FocusHandle,
    backend: std::sync::Arc<BackendHandle>,
    config_path: PathBuf,
    username: String,
    password: String,
    auth_mode: AuthMode,
    esurfing_url: String,
    wlanacip: String,
    wlanuserip: String,
    save_password: bool,
    enable_watchdog: bool,
    autostart: bool,
    state: SessionState,
    logs: VecDeque<String>,
}

impl Focusable for MainView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MainView {
    pub fn new(
        backend: std::sync::Arc<BackendHandle>,
        mut ui_rx: mpsc::UnboundedReceiver<UiUpdate>,
        show_menu_id: String,
        quit_menu_id: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let config_path = platform::default_config_path();
        let cfg = AppConfig::load(&config_path).unwrap_or_default();
        let mut logs = VecDeque::with_capacity(MAX_LOG_LINES);
        logs.push_back("欢迎使用 3suRfing（纯 Rust 原生版）".to_string());

        let password = if cfg.save_password
            && let Some(enc) = &cfg.password_enc
            && let Ok(uuid) = platform::read_hardware_uuid()
        {
            let key = platform::derive_key(&uuid);
            match platform::decrypt_secret(enc, &key) {
                Ok(p) => p,
                Err(_) => {
                    logs.push_back("本地密码解密失败（可能更换设备或文件被篡改）".to_string());
                    String::new()
                }
            }
        } else {
            String::new()
        };

        let auth_mode = match cfg.auth_mode.as_str() {
            "student" => AuthMode::Student,
            "teacher" => AuthMode::Teacher,
            _ => AuthMode::Auto,
        };

        let backend_for_poll = std::sync::Arc::clone(&backend);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;

                // Drain tray menu events.
                while let Ok(ev) = MenuEvent::receiver().try_recv() {
                    let id = ev.id().0.as_str();
                    if id == show_menu_id {
                        cx.update(|app| {
                            app.activate(true);
                        });
                    } else if id == quit_menu_id {
                        backend_for_poll.shutdown_and_logout();
                        cx.update(|app| {
                            app.quit();
                        });
                        return;
                    }
                }

                // Drain backend updates.
                let mut changed = false;
                while let Ok(update) = ui_rx.try_recv() {
                    if matches!(update, UiUpdate::Quit) {
                        cx.update(|app| {
                            app.quit();
                        });
                        return;
                    }
                    changed = true;
                    let _ = this.update(cx, |view, cx| {
                        match update {
                            UiUpdate::StateChanged(st) => view.state = st,
                            UiUpdate::Log(msg) => view.push_log(msg),
                            UiUpdate::PortalDetected(p) => {
                                if !p.portal_url.is_empty()
                                    && let Ok(parsed) = p.portal_url.split('/').nth(2).ok_or(())
                                {
                                    view.esurfing_url = parsed.to_string();
                                }
                                view.wlanacip = p.wlanacip;
                                view.wlanuserip = p.wlanuserip;
                                view.save_config();
                            }
                            UiUpdate::Quit => unreachable!("handled above"),
                        }
                        cx.notify();
                    });
                }

                if changed {
                    let _ = this.update(cx, |_, cx| cx.notify());
                }
            }
        })
        .detach();

        Self {
            tab: Tab::Login,
            active_field: ActiveField::Username,
            focus_handle: cx.focus_handle(),
            backend,
            config_path,
            username: cfg.username,
            password,
            auth_mode,
            esurfing_url: cfg.esurfing_url,
            wlanacip: cfg.wlanacip,
            wlanuserip: cfg.wlanuserip,
            save_password: cfg.save_password,
            enable_watchdog: cfg.enable_watchdog,
            autostart: cfg.autostart,
            state: SessionState::Disconnected,
            logs,
        }
    }

    fn push_log(&mut self, line: String) {
        if self.logs.len() >= MAX_LOG_LINES {
            self.logs.pop_front();
        }
        self.logs.push_back(line);
    }

    fn active_buffer_mut(&mut self) -> &mut String {
        match self.active_field {
            ActiveField::Username => &mut self.username,
            ActiveField::Password => &mut self.password,
            ActiveField::EsurfingUrl => &mut self.esurfing_url,
            ActiveField::WlanAcIp => &mut self.wlanacip,
            ActiveField::WlanUserIp => &mut self.wlanuserip,
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.platform && keystroke.key.eq_ignore_ascii_case("v") {
            if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                let buf = self.active_buffer_mut();
                buf.push_str(text.trim_end_matches(['\r', '\n']));
                cx.notify();
            }
            return;
        }

        if keystroke.key == "backspace" {
            self.active_buffer_mut().pop();
            cx.notify();
            return;
        }

        if let Some(ch) = &keystroke.key_char
            && !keystroke.modifiers.control
            && !keystroke.modifiers.platform
            && !ch.chars().any(char::is_control)
        {
            self.active_buffer_mut().push_str(ch);
            cx.notify();
        }
    }

    fn save_config(&mut self) {
        let password_enc = if self.save_password && !self.password.is_empty() {
            platform::read_hardware_uuid().ok().and_then(|uuid| {
                platform::encrypt_secret(&self.password, &platform::derive_key(&uuid)).ok()
            })
        } else {
            None
        };

        let mode_str = match self.auth_mode {
            AuthMode::Auto => "auto",
            AuthMode::Student => "student",
            AuthMode::Teacher => "teacher",
        };

        let cfg = AppConfig {
            username: self.username.clone(),
            password_enc,
            auth_mode: mode_str.to_string(),
            esurfing_url: self.esurfing_url.clone(),
            wlanacip: self.wlanacip.clone(),
            wlanuserip: self.wlanuserip.clone(),
            save_password: self.save_password,
            auto_connect: false,
            enable_watchdog: self.enable_watchdog,
            autostart: self.autostart,
        };
        match cfg.save(&self.config_path) {
            Ok(()) => self.push_log("配置已保存".to_string()),
            Err(e) => self.push_log(format!("保存配置失败：{e}")),
        }
    }

    fn toggle_autostart(&mut self, cx: &mut Context<Self>) {
        let next = !self.autostart;
        if let Ok(exe) = std::env::current_exe() {
            match platform::set_autostart(next, &exe) {
                Ok(()) => {
                    self.autostart = next;
                    self.push_log(if next {
                        format!("已开启开机自启（{}）", platform::AUTOSTART_LABEL)
                    } else {
                        "已关闭开机自启".to_string()
                    });
                    self.save_config();
                }
                Err(e) => self.push_log(format!("切换开机自启失败：{e}")),
            }
        }
        cx.notify();
    }

    fn render_input(
        &self,
        id: &'static str,
        label: &'static str,
        value: &str,
        masked: bool,
        field: ActiveField,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let focused = self.active_field == field;
        let display: SharedString = if value.is_empty() {
            "点击输入...".into()
        } else if masked {
            "•".repeat(value.chars().count()).into()
        } else {
            value.to_string().into()
        };
        let text_color = if value.is_empty() { 0x6c7086 } else { 0xcdd6f4 };
        let border_color = if focused { 0x89b4fa } else { 0x45475a };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(rgb(0xa6adc8)).child(label))
            .child(
                div()
                    .id(id)
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(rgb(0x313244))
                    .border_1()
                    .border_color(rgb(border_color))
                    .text_sm()
                    .text_color(rgb(text_color))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.active_field = field;
                        window.focus(&view.focus_handle, cx);
                        cx.notify();
                    }))
                    .child(display),
            )
    }

    fn render_status_badge(&self) -> impl IntoElement {
        let (label, color): (String, u32) = match &self.state {
            SessionState::Disconnected => ("未连接".into(), 0x6c7086),
            SessionState::Connecting => ("连接中...".into(), 0xf9e2af),
            SessionState::Connected => ("已连接".into(), 0xa6e3a1),
            SessionState::Cooldown { seconds } => (format!("冷却中 {seconds}s"), 0xfab387),
            SessionState::FatalError(_) => ("错误".into(), 0xf38ba8),
        };
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(0x313244))
            .text_xs()
            .text_color(rgb(color))
            .child(label)
    }
}

impl Render for MainView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_connected = matches!(
            self.state,
            SessionState::Connected | SessionState::Connecting
        );
        let tab = self.tab;

        let mut root = div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .flex_col()
            .size_full()
            .p_4()
            .gap_3()
            .bg(rgb(0x1e1e2e))
            .text_color(rgb(0xcdd6f4));

        // Header + tabs
        root = root.child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().text_lg().child("3suRfing"))
                        .child(self.render_status_badge()),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .id("tab-login")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .cursor_pointer()
                                .bg(rgb(if tab == Tab::Login {
                                    0x89b4fa
                                } else {
                                    0x313244
                                }))
                                .text_color(rgb(if tab == Tab::Login {
                                    0x11111b
                                } else {
                                    0xcdd6f4
                                }))
                                .text_xs()
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.tab = Tab::Login;
                                    cx.notify();
                                }))
                                .child("登录"),
                        )
                        .child(
                            div()
                                .id("tab-settings")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .cursor_pointer()
                                .bg(rgb(if tab == Tab::Settings {
                                    0x89b4fa
                                } else {
                                    0x313244
                                }))
                                .text_color(rgb(if tab == Tab::Settings {
                                    0x11111b
                                } else {
                                    0xcdd6f4
                                }))
                                .text_xs()
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.tab = Tab::Settings;
                                    cx.notify();
                                }))
                                .child("设置"),
                        ),
                ),
        );

        match tab {
            Tab::Login => {
                root = root
                    .child(self.render_input(
                        "input-user",
                        "账号",
                        &self.username,
                        false,
                        ActiveField::Username,
                        cx,
                    ))
                    .child(self.render_input(
                        "input-pass",
                        "密码",
                        &self.password,
                        true,
                        ActiveField::Password,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(div().text_xs().text_color(rgb(0xa6adc8)).child("模式:"))
                            .child(self.mode_chip("mode-auto", "自动", AuthMode::Auto, cx))
                            .child(self.mode_chip("mode-student", "学生端", AuthMode::Student, cx))
                            .child(self.mode_chip("mode-teacher", "教师端", AuthMode::Teacher, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(self.toggle_chip(
                                "toggle-save",
                                "保存密码",
                                self.save_password,
                                cx.listener(|view, _, _, cx| {
                                    view.save_password = !view.save_password;
                                    view.save_config();
                                    cx.notify();
                                }),
                            ))
                            .child(self.toggle_chip(
                                "toggle-watchdog",
                                "看门狗",
                                self.enable_watchdog,
                                cx.listener(|view, _, _, cx| {
                                    view.enable_watchdog = !view.enable_watchdog;
                                    view.save_config();
                                    cx.notify();
                                }),
                            ))
                            .child(self.toggle_chip(
                                "toggle-autostart",
                                "开机自启",
                                self.autostart,
                                cx.listener(|view, _, _, cx| {
                                    view.toggle_autostart(cx);
                                }),
                            )),
                    )
                    .child(
                        div()
                            .id("btn-connect")
                            .py_2()
                            .rounded_md()
                            .flex()
                            .justify_center()
                            .cursor_pointer()
                            .bg(rgb(if is_connected { 0xf38ba8 } else { 0x89b4fa }))
                            .text_color(rgb(0x11111b))
                            .text_sm()
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if is_connected {
                                    view.backend.send(AppCommand::Disconnect);
                                } else {
                                    view.save_config();
                                    view.backend.send(AppCommand::Connect(ConnectRequest {
                                        username: view.username.clone(),
                                        password: view.password.clone(),
                                        auth_mode: view.auth_mode,
                                        esurfing_url: view.esurfing_url.clone(),
                                        wlanacip: view.wlanacip.clone(),
                                        wlanuserip: view.wlanuserip.clone(),
                                        enable_watchdog: view.enable_watchdog,
                                    }));
                                }
                                cx.notify();
                            }))
                            .child(if is_connected {
                                "断开并下线"
                            } else {
                                "连接校园网"
                            }),
                    );
            }
            Tab::Settings => {
                root = root
                    .child(self.render_input(
                        "input-portal",
                        "门户地址 (esurfingurl)",
                        &self.esurfing_url,
                        false,
                        ActiveField::EsurfingUrl,
                        cx,
                    ))
                    .child(self.render_input(
                        "input-acip",
                        "AC IP (wlanacip)",
                        &self.wlanacip,
                        false,
                        ActiveField::WlanAcIp,
                        cx,
                    ))
                    .child(self.render_input(
                        "input-userip",
                        "用户 IP (wlanuserip)",
                        &self.wlanuserip,
                        false,
                        ActiveField::WlanUserIp,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .id("btn-detect")
                                    .px_4()
                                    .py_2()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(rgb(0x45475a))
                                    .text_sm()
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.backend.send(AppCommand::DetectPortal);
                                        cx.notify();
                                    }))
                                    .child("自动探测门户"),
                            )
                            .child(
                                div()
                                    .id("btn-save")
                                    .px_4()
                                    .py_2()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(rgb(0xa6e3a1))
                                    .text_color(rgb(0x11111b))
                                    .text_sm()
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.save_config();
                                        cx.notify();
                                    }))
                                    .child("保存配置"),
                            ),
                    );
            }
        }

        // Live log panel (tail of up to 1000 buffered lines)
        let mut log_col = div()
            .flex()
            .flex_col()
            .flex_1()
            .p_2()
            .gap_1()
            .rounded_md()
            .bg(rgb(0x11111b))
            .overflow_hidden();
        let start = self.logs.len().saturating_sub(14);
        for line in self.logs.iter().skip(start) {
            log_col = log_col.child(
                div()
                    .text_xs()
                    .text_color(rgb(0xa6adc8))
                    .child(line.clone()),
            );
        }

        root.child(div().text_xs().text_color(rgb(0x6c7086)).child("运行日志"))
            .child(log_col)
    }
}

impl MainView {
    fn mode_chip(
        &self,
        id: &'static str,
        label: &'static str,
        mode: AuthMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.auth_mode == mode;
        div()
            .id(id)
            .px_3()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .bg(rgb(if active { 0x89b4fa } else { 0x313244 }))
            .text_color(rgb(if active { 0x11111b } else { 0xcdd6f4 }))
            .text_xs()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.auth_mode = mode;
                cx.notify();
            }))
            .child(label)
    }

    fn toggle_chip(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .bg(rgb(if on { 0x45475a } else { 0x181825 }))
            .text_color(rgb(if on { 0xa6e3a1 } else { 0x6c7086 }))
            .text_xs()
            .on_click(on_click)
            .child(format!("{} {}", if on { "●" } else { "○" }, label))
    }
}
