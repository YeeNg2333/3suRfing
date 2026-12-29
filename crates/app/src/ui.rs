//! GPUI native desktop UI for 3suRfing.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use core_auth::teacher::AuthMode;
use core_auth::watchdog::SessionState;
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, KeyDownEvent, Pixels, Render,
    ScrollHandle, SharedString, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb,
    size,
};
use tokio::sync::mpsc;
use tray_icon::menu::MenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct InputState {
    text: String,
    /// Cursor position as a Unicode scalar (`char`) index in `0..=text.chars().count()`.
    cursor: usize,
}

impl InputState {
    fn new(text: String) -> Self {
        let cursor = text.chars().count();
        Self { text, cursor }
    }

    fn char_len(&self) -> usize {
        self.text.chars().count()
    }

    fn byte_index(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map_or(self.text.len(), |(i, _)| i)
    }

    fn insert_str(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let byte_idx = self.byte_index(self.cursor);
        self.text.insert_str(byte_idx, s);
        self.cursor += s.chars().count();
    }

    fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let end = self.byte_index(self.cursor);
        let start = self.byte_index(self.cursor - 1);
        self.text.drain(start..end);
        self.cursor -= 1;
    }

    fn delete(&mut self) {
        let len = self.char_len();
        if self.cursor >= len {
            return;
        }
        let start = self.byte_index(self.cursor);
        let end = self.byte_index(self.cursor + 1);
        self.text.drain(start..end);
    }

    fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    fn move_right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.char_len());
    }

    fn move_home(&mut self) {
        self.cursor = 0;
    }

    fn move_end(&mut self) {
        self.cursor = self.char_len();
    }

    fn set_text(&mut self, text: String) {
        self.cursor = text.chars().count();
        self.text = text;
    }

    fn split_display(&self, masked: bool) -> (String, String) {
        let len = self.char_len();
        let clamped = self.cursor.min(len);
        if masked {
            ("•".repeat(clamped), "•".repeat(len - clamped))
        } else {
            let byte_idx = self.byte_index(clamped);
            (
                self.text[..byte_idx].to_string(),
                self.text[byte_idx..].to_string(),
            )
        }
    }
}

pub struct AppState {
    tab: Tab,
    active_field: ActiveField,
    cursor_visible: bool,
    cursor_ticks: u8,
    backend: Arc<BackendHandle>,
    config_path: PathBuf,
    log_path: PathBuf,
    username: InputState,
    password: InputState,
    auth_mode: AuthMode,
    esurfing_url: InputState,
    wlanacip: InputState,
    wlanuserip: InputState,
    save_password: bool,
    enable_watchdog: bool,
    autostart: bool,
    state: SessionState,
    logs: VecDeque<String>,
    log_seq: u64,
}

impl AppState {
    pub fn new(
        backend: Arc<BackendHandle>,
        mut ui_rx: mpsc::UnboundedReceiver<UiUpdate>,
        show_menu_id: String,
        quit_menu_id: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let config_path = platform::default_config_path();
        let log_path = platform::default_log_path();
        let cfg = AppConfig::load(&config_path).unwrap_or_default();
        let logs = VecDeque::with_capacity(MAX_LOG_LINES);
        let mut startup_logs = vec![
            "欢迎使用 3suRfing（纯 Rust 原生版）".to_string(),
            format!("日志文件：{}", log_path.display()),
        ];

        let password = if cfg.save_password
            && let Some(enc) = &cfg.password_enc
            && let Ok(uuid) = platform::read_hardware_uuid()
        {
            let key = platform::derive_key(&uuid);
            match platform::decrypt_secret(enc, &key) {
                Ok(p) => p,
                Err(_) => {
                    startup_logs.push("本地密码解密失败（可能更换设备或文件被篡改）".to_string());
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

        let backend_for_poll = Arc::clone(&backend);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;

                // Drain tray menu events.
                while let Ok(ev) = MenuEvent::receiver().try_recv() {
                    let id = ev.id().0.as_str();
                    if id == show_menu_id {
                        if let Some(entity) = this.upgrade() {
                            cx.update(|app| {
                                open_or_focus_main_window(&entity, app);
                            });
                        }
                    } else if id == quit_menu_id {
                        backend_for_poll.shutdown_and_logout();
                        cx.update(|app| {
                            app.quit();
                        });
                        return;
                    }
                }

                while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
                    if cfg!(target_os = "windows")
                        && matches!(
                            ev,
                            TrayIconEvent::Click {
                                button: MouseButton::Left,
                                button_state: MouseButtonState::Up,
                                ..
                            }
                        )
                        && let Some(entity) = this.upgrade()
                    {
                        cx.update(|app| {
                            open_or_focus_main_window(&entity, app);
                        });
                    }
                }

                // Blink cursor roughly every 500ms (5 x 100ms ticks).
                let _ = this.update(cx, |state, cx| {
                    state.cursor_ticks = state.cursor_ticks.wrapping_add(1);
                    if state.cursor_ticks >= 5 {
                        state.cursor_ticks = 0;
                        state.cursor_visible = !state.cursor_visible;
                        cx.notify();
                    }
                });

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
                    let _ = this.update(cx, |state, cx| {
                        match update {
                            UiUpdate::StateChanged(st) => state.state = st,
                            UiUpdate::Log(msg) => state.push_log(msg),
                            UiUpdate::PortalDetected(p) => {
                                let host = core_auth::teacher::normalize_portal_host(&p.portal_url);
                                if !host.is_empty() {
                                    state.esurfing_url.set_text(host);
                                }
                                state.wlanacip.set_text(p.wlanacip);
                                state.wlanuserip.set_text(p.wlanuserip);
                                state.save_config();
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

        let mut this = Self {
            tab: Tab::Login,
            active_field: ActiveField::Username,
            cursor_visible: true,
            cursor_ticks: 0,
            backend,
            config_path,
            log_path,
            username: InputState::new(cfg.username),
            password: InputState::new(password),
            auth_mode,
            esurfing_url: InputState::new(cfg.esurfing_url),
            wlanacip: InputState::new(cfg.wlanacip),
            wlanuserip: InputState::new(cfg.wlanuserip),
            save_password: cfg.save_password,
            enable_watchdog: cfg.enable_watchdog,
            autostart: cfg.autostart,
            state: SessionState::Disconnected,
            logs,
            log_seq: 0,
        };
        for line in startup_logs {
            this.push_log(line);
        }
        this
    }

    fn push_log(&mut self, line: String) {
        let ts = core_auth::protocol::client::format_local_time();
        platform::append_log_line(&self.log_path, &ts, &line);
        if self.logs.len() >= MAX_LOG_LINES {
            self.logs.pop_front();
        }
        self.logs.push_back(line);
        self.log_seq = self.log_seq.wrapping_add(1);
    }

    fn reset_cursor_blink(&mut self) {
        self.cursor_visible = true;
        self.cursor_ticks = 0;
    }

    fn active_input_mut(&mut self) -> &mut InputState {
        match self.active_field {
            ActiveField::Username => &mut self.username,
            ActiveField::Password => &mut self.password,
            ActiveField::EsurfingUrl => &mut self.esurfing_url,
            ActiveField::WlanAcIp => &mut self.wlanacip,
            ActiveField::WlanUserIp => &mut self.wlanuserip,
        }
    }

    fn save_config(&mut self) {
        let trimmed_user = self.username.text.trim().to_string();
        if trimmed_user != self.username.text {
            self.username.set_text(trimmed_user);
        }
        let normalized_portal = core_auth::teacher::normalize_portal_host(&self.esurfing_url.text);
        if normalized_portal != self.esurfing_url.text {
            self.esurfing_url.set_text(normalized_portal);
        }
        let trimmed_acip = self.wlanacip.text.trim().to_string();
        if trimmed_acip != self.wlanacip.text {
            self.wlanacip.set_text(trimmed_acip);
        }
        let trimmed_userip = self.wlanuserip.text.trim().to_string();
        if trimmed_userip != self.wlanuserip.text {
            self.wlanuserip.set_text(trimmed_userip);
        }

        let password_enc = if self.save_password && !self.password.text.is_empty() {
            platform::read_hardware_uuid().ok().and_then(|uuid| {
                platform::encrypt_secret(&self.password.text, &platform::derive_key(&uuid)).ok()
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
            username: self.username.text.clone(),
            password_enc,
            auth_mode: mode_str.to_string(),
            esurfing_url: self.esurfing_url.text.clone(),
            wlanacip: self.wlanacip.text.clone(),
            wlanuserip: self.wlanuserip.text.clone(),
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
}

pub fn open_or_focus_main_window(state: &Entity<AppState>, cx: &mut App) {
    if let Some(win) = cx.windows().first().copied() {
        let _ = win.update(cx, |_, window, _| {
            window.activate_window();
        });
        cx.activate(true);
        return;
    }

    let bounds = Bounds::centered(None, size(px(520.0), px(640.0)), cx);
    let state_for_view = state.clone();
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        },
        move |_, cx| cx.new(|cx| MainView::new(state_for_view, cx)),
    )
    .detach_and_log_err(cx);
    cx.activate(true);
}

const BOTTOM_SNAP_THRESHOLD_PX: f32 = 8.0;

fn is_log_scroll_at_bottom(offset_y: Pixels, max_offset_y: Pixels) -> bool {
    let distance_from_bottom = offset_y + max_offset_y;
    max_offset_y <= px(0.0) || distance_from_bottom <= px(BOTTOM_SNAP_THRESHOLD_PX)
}

pub struct MainView {
    state: Entity<AppState>,
    focus_handle: FocusHandle,
    log_scroll: ScrollHandle,
    last_rendered_log_seq: Option<u64>,
}

impl Focusable for MainView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MainView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let log_scroll = ScrollHandle::new();
        log_scroll.scroll_to_bottom();
        Self {
            state,
            focus_handle: cx.focus_handle(),
            log_scroll,
            last_rendered_log_seq: None,
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        #[cfg(target_os = "macos")]
        let is_paste_mod = keystroke.modifiers.platform;
        #[cfg(not(target_os = "macos"))]
        let is_paste_mod = keystroke.modifiers.control;

        if is_paste_mod && keystroke.key.eq_ignore_ascii_case("v") {
            if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                self.state.update(cx, |state, cx| {
                    state
                        .active_input_mut()
                        .insert_str(text.trim_end_matches(['\r', '\n']));
                    state.reset_cursor_blink();
                    cx.notify();
                });
            }
            return;
        }

        match keystroke.key.as_str() {
            "backspace" => {
                self.state.update(cx, |state, cx| {
                    state.active_input_mut().backspace();
                    state.reset_cursor_blink();
                    cx.notify();
                });
                return;
            }
            "delete" => {
                self.state.update(cx, |state, cx| {
                    state.active_input_mut().delete();
                    state.reset_cursor_blink();
                    cx.notify();
                });
                return;
            }
            "left" => {
                self.state.update(cx, |state, cx| {
                    state.active_input_mut().move_left();
                    state.reset_cursor_blink();
                    cx.notify();
                });
                return;
            }
            "right" => {
                self.state.update(cx, |state, cx| {
                    state.active_input_mut().move_right();
                    state.reset_cursor_blink();
                    cx.notify();
                });
                return;
            }
            "home" => {
                self.state.update(cx, |state, cx| {
                    state.active_input_mut().move_home();
                    state.reset_cursor_blink();
                    cx.notify();
                });
                return;
            }
            "end" => {
                self.state.update(cx, |state, cx| {
                    state.active_input_mut().move_end();
                    state.reset_cursor_blink();
                    cx.notify();
                });
                return;
            }
            _ => {}
        }

        if let Some(ch) = &keystroke.key_char
            && !keystroke.modifiers.control
            && !keystroke.modifiers.platform
            && !ch.chars().any(char::is_control)
        {
            self.state.update(cx, |state, cx| {
                state.active_input_mut().insert_str(ch);
                state.reset_cursor_blink();
                cx.notify();
            });
        }
    }

    fn render_input(
        &self,
        id: &'static str,
        label: &'static str,
        input: &InputState,
        masked: bool,
        field: ActiveField,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let st = self.state.read(cx);
        let focused = st.active_field == field;
        let cursor_visible = st.cursor_visible;
        let border_color = if focused { 0x89b4fa } else { 0x45475a };
        let caret_color = if focused && cursor_visible {
            0x89b4fa
        } else {
            0x313244
        };
        let caret = div().w(px(1.5)).h(px(16.0)).bg(rgb(caret_color));

        let mut content = div().flex().flex_row().items_center();
        if input.text.is_empty() {
            if focused {
                content = content.child(caret);
            }
            content = content.child(div().text_color(rgb(0x6c7086)).child("点击输入..."));
        } else {
            let (before, after) = input.split_display(masked);
            content = content
                .text_color(rgb(0xcdd6f4))
                .child(SharedString::from(before));
            if focused {
                content = content.child(caret);
            }
            content = content.child(SharedString::from(after));
        }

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
                    .cursor_text()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.state.update(cx, |state, cx| {
                            if state.active_field != field {
                                state.active_field = field;
                                state.active_input_mut().move_end();
                            }
                            state.reset_cursor_blink();
                            cx.notify();
                        });
                        window.focus(&view.focus_handle, cx);
                    }))
                    .child(content),
            )
    }

    fn render_status_badge(session_state: &SessionState) -> impl IntoElement {
        let (label, color): (String, u32) = match session_state {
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

    fn mode_chip(
        &self,
        id: &'static str,
        label: &'static str,
        mode: AuthMode,
        current_mode: AuthMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = current_mode == mode;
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
                view.state.update(cx, |state, cx| {
                    state.auth_mode = mode;
                    cx.notify();
                });
            }))
            .child(label)
    }

    fn toggle_chip(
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

impl Render for MainView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.state.read(cx);
        let tab = st.tab;
        let username = st.username.clone();
        let password = st.password.clone();
        let auth_mode = st.auth_mode;
        let esurfing_url = st.esurfing_url.clone();
        let wlanacip = st.wlanacip.clone();
        let wlanuserip = st.wlanuserip.clone();
        let save_password = st.save_password;
        let enable_watchdog = st.enable_watchdog;
        let autostart = st.autostart;
        let session_state = st.state.clone();
        let log_seq = st.log_seq;
        let logs: Vec<String> = st.logs.iter().cloned().collect();
        if self.last_rendered_log_seq != Some(log_seq) {
            if self.last_rendered_log_seq.is_none()
                || is_log_scroll_at_bottom(
                    self.log_scroll.offset().y,
                    self.log_scroll.max_offset().y,
                )
            {
                self.log_scroll.scroll_to_bottom();
            }
            self.last_rendered_log_seq = Some(log_seq);
        }

        let is_connected = matches!(
            session_state,
            SessionState::Connected | SessionState::Connecting | SessionState::Cooldown { .. }
        );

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
                        .child(Self::render_status_badge(&session_state)),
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
                                    view.state.update(cx, |state, cx| {
                                        state.tab = Tab::Login;
                                        cx.notify();
                                    });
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
                                    view.state.update(cx, |state, cx| {
                                        state.tab = Tab::Settings;
                                        cx.notify();
                                    });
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
                        &username,
                        false,
                        ActiveField::Username,
                        cx,
                    ))
                    .child(self.render_input(
                        "input-pass",
                        "密码",
                        &password,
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
                            .child(self.mode_chip(
                                "mode-auto",
                                "自动",
                                AuthMode::Auto,
                                auth_mode,
                                cx,
                            ))
                            .child(self.mode_chip(
                                "mode-student",
                                "学生端",
                                AuthMode::Student,
                                auth_mode,
                                cx,
                            ))
                            .child(self.mode_chip(
                                "mode-teacher",
                                "教师端",
                                AuthMode::Teacher,
                                auth_mode,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(Self::toggle_chip(
                                "toggle-save",
                                "保存密码",
                                save_password,
                                cx.listener(|view, _, _, cx| {
                                    view.state.update(cx, |state, cx| {
                                        state.save_password = !state.save_password;
                                        state.save_config();
                                        cx.notify();
                                    });
                                }),
                            ))
                            .child(Self::toggle_chip(
                                "toggle-watchdog",
                                "看门狗",
                                enable_watchdog,
                                cx.listener(|view, _, _, cx| {
                                    view.state.update(cx, |state, cx| {
                                        state.enable_watchdog = !state.enable_watchdog;
                                        state.save_config();
                                        cx.notify();
                                    });
                                }),
                            ))
                            .child(Self::toggle_chip(
                                "toggle-autostart",
                                "开机自启",
                                autostart,
                                cx.listener(|view, _, _, cx| {
                                    view.state.update(cx, |state, cx| {
                                        state.toggle_autostart(cx);
                                    });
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
                                view.state.update(cx, |state, cx| {
                                    if is_connected {
                                        state.backend.send(AppCommand::Disconnect);
                                    } else {
                                        state.save_config();
                                        state.backend.send(AppCommand::Connect(ConnectRequest {
                                            username: state.username.text.clone(),
                                            password: state.password.text.clone(),
                                            auth_mode: state.auth_mode,
                                            esurfing_url: state.esurfing_url.text.clone(),
                                            wlanacip: state.wlanacip.text.clone(),
                                            wlanuserip: state.wlanuserip.text.clone(),
                                            enable_watchdog: state.enable_watchdog,
                                        }));
                                    }
                                    cx.notify();
                                });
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
                        &esurfing_url,
                        false,
                        ActiveField::EsurfingUrl,
                        cx,
                    ))
                    .child(self.render_input(
                        "input-acip",
                        "AC IP (wlanacip)",
                        &wlanacip,
                        false,
                        ActiveField::WlanAcIp,
                        cx,
                    ))
                    .child(self.render_input(
                        "input-userip",
                        "用户 IP (wlanuserip)",
                        &wlanuserip,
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
                                        view.state.update(cx, |state, cx| {
                                            state.backend.send(AppCommand::DetectPortal);
                                            cx.notify();
                                        });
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
                                        view.state.update(cx, |state, cx| {
                                            state.save_config();
                                            cx.notify();
                                        });
                                    }))
                                    .child("保存配置"),
                            ),
                    );
            }
        }

        let mut log_col = div()
            .id("log-panel")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .p_2()
            .gap_1()
            .rounded_md()
            .bg(rgb(0x11111b))
            .overflow_y_scroll()
            .track_scroll(&self.log_scroll);
        for line in logs {
            log_col = log_col.child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(rgb(0xa6adc8))
                    .child(line),
            );
        }

        root.child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(div().text_xs().text_color(rgb(0x6c7086)).child("运行日志"))
                .child(
                    div()
                        .id("btn-copy-logs")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(0x313244))
                        .text_xs()
                        .text_color(rgb(0xcdd6f4))
                        .cursor_pointer()
                        .on_click(cx.listener(|view, _, _, cx| {
                            let all_logs = view
                                .state
                                .read(cx)
                                .logs
                                .iter()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join("\n");
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(all_logs));
                            view.state.update(cx, |state, cx| {
                                state.push_log("已复制运行日志到剪贴板".to_string());
                                cx.notify();
                            });
                        }))
                        .child("复制日志"),
                ),
        )
        .child(log_col)
    }
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::{InputState, is_log_scroll_at_bottom};

    #[test]
    fn log_scroll_bottom_detection_tracks_gpui_negative_offset() {
        assert!(is_log_scroll_at_bottom(px(0.0), px(0.0)));
        assert!(is_log_scroll_at_bottom(px(-200.0), px(200.0)));
        assert!(is_log_scroll_at_bottom(px(-192.0), px(200.0)));
        assert!(!is_log_scroll_at_bottom(px(-191.0), px(200.0)));
        assert!(!is_log_scroll_at_bottom(px(0.0), px(200.0)));
    }

    #[test]
    fn input_state_cursor_movement_and_editing() {
        let mut s = InputState::new("ab中c".into());
        assert_eq!(s.split_display(false), ("ab中c".into(), "".into()));

        s.move_left();
        s.move_left();
        assert_eq!(s.split_display(false), ("ab".into(), "中c".into()));
        assert_eq!(s.split_display(true), ("••".into(), "••".into()));

        s.insert_str("X");
        assert_eq!(s.text, "abX中c");
        assert_eq!(s.split_display(false), ("abX".into(), "中c".into()));

        s.backspace();
        assert_eq!(s.text, "ab中c");

        s.delete();
        assert_eq!(s.text, "abc");
        assert_eq!(s.split_display(false), ("ab".into(), "c".into()));

        s.move_home();
        s.backspace();
        assert_eq!(s.text, "abc");
        s.insert_str("0");
        assert_eq!(s.text, "0abc");

        s.move_end();
        s.delete();
        s.move_right();
        assert_eq!(s.text, "0abc");
        assert_eq!(s.split_display(false), ("0abc".into(), "".into()));
    }
}
