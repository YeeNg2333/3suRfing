//! GPUI native desktop UI for 3suRfing (3-screen industrial terminal layout).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_auth::teacher::AuthMode;
use core_auth::watchdog::SessionState;
#[cfg(not(target_os = "linux"))]
use gpui::WindowControlArea;
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, Pixels, Render,
    ScrollHandle, SharedString, TitlebarOptions, Window, WindowBounds, WindowOptions, div, img,
    point, prelude::*, px, rgb, size, svg,
};
use tokio::sync::mpsc;
use tray_icon::menu::MenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

use crate::backend::{AppCommand, BackendHandle, ConnectRequest, UiUpdate};
use crate::platform::{self, AppConfig};
use crate::theme;

const MAX_LOG_LINES: usize = 1000;
const BOTTOM_SNAP_THRESHOLD_PX: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightPane {
    SignIn,
    Diagnostics,
    Terminal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveField {
    Username,
    Password,
    EsurfingUrl,
    WlanAcIp,
    WlanUserIp,
}

fn next_pane_on_session_change(current: RightPane, state: &SessionState) -> RightPane {
    match state {
        SessionState::Connecting | SessionState::Connected | SessionState::Cooldown { .. } => {
            RightPane::Terminal
        }
        SessionState::Disconnected => {
            if current == RightPane::Diagnostics {
                RightPane::Diagnostics
            } else {
                RightPane::SignIn
            }
        }
        SessionState::FatalError(_) => RightPane::Terminal,
    }
}

fn is_brand_pane_activated(state: &SessionState) -> bool {
    matches!(
        state,
        SessionState::Connecting | SessionState::Connected | SessionState::Cooldown { .. }
    )
}

fn wifi_flow_step_ticks(state: &SessionState) -> Option<u8> {
    match state {
        SessionState::Connecting | SessionState::Cooldown { .. } => Some(2),
        SessionState::Connected => Some(5),
        SessionState::Disconnected | SessionState::FatalError(_) => None,
    }
}

const BRAND_FADE_DURATION: Duration = Duration::from_millis(320);

fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

fn lerp_rgb(from: u32, to: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let lerp_ch = |shift: u32| -> u32 {
        let a = ((from >> shift) & 0xff) as f32;
        let b = ((to >> shift) & 0xff) as f32;
        (a + (b - a) * t).round().clamp(0.0, 255.0) as u32
    };
    (lerp_ch(16) << 16) | (lerp_ch(8) << 8) | lerp_ch(0)
}

#[derive(Debug, Clone, Copy)]
struct BrandFade {
    from: f32,
    target: f32,
    started_at: Option<Instant>,
}

impl BrandFade {
    fn new(activated: bool) -> Self {
        let val = if activated { 1.0 } else { 0.0 };
        Self {
            from: val,
            target: val,
            started_at: None,
        }
    }

    fn value_at(&self, now: Instant) -> (f32, bool) {
        let Some(started_at) = self.started_at else {
            return (self.target, false);
        };
        let elapsed = now.saturating_duration_since(started_at).as_secs_f32();
        let raw = (elapsed / BRAND_FADE_DURATION.as_secs_f32()).clamp(0.0, 1.0);
        if raw >= 1.0 {
            return (self.target, false);
        }
        let eased = ease_in_out_cubic(raw);
        (self.from + (self.target - self.from) * eased, true)
    }

    fn set_target(&mut self, activated: bool, now: Instant) {
        let next = if activated { 1.0 } else { 0.0 };
        if (self.target - next).abs() < f32::EPSILON {
            return;
        }
        let (current, _) = self.value_at(now);
        self.from = current;
        self.target = next;
        self.started_at = Some(now);
    }
}

fn wifi_arc_opacities(phase: u8) -> [f32; 3] {
    match phase % 4 {
        0 => [0.0, 0.0, 0.0],
        1 => [1.0, 0.0, 0.0],
        2 => [1.0, 1.0, 0.0],
        _ => [1.0, 1.0, 1.0],
    }
}

fn format_elapsed(elapsed: Duration) -> String {
    let total_secs = elapsed.as_secs();
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

fn render_pane_header(
    index_label: &'static str,
    heading: &'static str,
    subtitle: impl Into<SharedString>,
    right_badge: Option<gpui::AnyElement>,
) -> impl IntoElement {
    let mut top_row = div()
        .w_full()
        .h(px(22.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(div().w(px(15.0)).h(px(7.0)).bg(rgb(theme::INK_PRIMARY)))
                .child(
                    div()
                        .font_family(theme::MONO_FONT)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme::INK_SECONDARY))
                        .child(index_label),
                ),
        );
    if let Some(badge) = right_badge {
        top_row = top_row.child(badge);
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(6.0))
        .child(top_row)
        .child(
            div()
                .text_size(px(32.0))
                .font_weight(FontWeight::BOLD)
                .line_height(px(38.0))
                .text_color(rgb(theme::INK_PRIMARY))
                .child(heading),
        )
        .child(
            div()
                .w_full()
                .h(px(20.0))
                .line_height(px(20.0))
                .overflow_hidden()
                .text_size(px(14.0))
                .text_color(rgb(theme::INK_SECONDARY))
                .child(subtitle.into()),
        )
}

fn render_tight_label(
    text: &str,
    size_px: f32,
    weight: FontWeight,
    color: u32,
    tracking_px: f32,
) -> impl IntoElement {
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .text_size(px(size_px))
        .font_weight(weight)
        .text_color(rgb(color));
    for (idx, ch) in text.chars().enumerate() {
        let mut cell = div().child(ch.to_string());
        if idx > 0 {
            cell = cell.ml(px(tracking_px));
        }
        row = row.child(cell);
    }
    row
}

fn is_log_scroll_at_bottom(offset_y: Pixels, max_offset_y: Pixels) -> bool {
    let distance_from_bottom = offset_y + max_offset_y;
    max_offset_y <= px(0.0) || distance_from_bottom <= px(BOTTOM_SNAP_THRESHOLD_PX)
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
    pane: RightPane,
    active_field: ActiveField,
    password_visible: bool,
    connected_since: Option<Instant>,
    last_elapsed_sec: u64,
    wifi_flow_phase: u8,
    wifi_flow_ticks: u8,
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
                    if cfg!(any(target_os = "windows", target_os = "linux"))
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

                // Blink cursor every ~500ms, advance Wi-Fi arc flow, and tick elapsed timer.
                let _ = this.update(cx, |state, cx| {
                    let mut should_notify = false;
                    state.cursor_ticks = state.cursor_ticks.wrapping_add(1);
                    if state.cursor_ticks >= 5 {
                        state.cursor_ticks = 0;
                        state.cursor_visible = !state.cursor_visible;
                        should_notify = true;
                    }
                    if let Some(step) = wifi_flow_step_ticks(&state.state) {
                        state.wifi_flow_ticks = state.wifi_flow_ticks.saturating_add(1);
                        if state.wifi_flow_ticks >= step {
                            state.wifi_flow_ticks = 0;
                            state.wifi_flow_phase = (state.wifi_flow_phase + 1) % 4;
                            should_notify = true;
                        }
                    } else if state.wifi_flow_phase != 0 || state.wifi_flow_ticks != 0 {
                        state.wifi_flow_phase = 0;
                        state.wifi_flow_ticks = 0;
                        should_notify = true;
                    }
                    if let Some(since) = state.connected_since {
                        let secs = since.elapsed().as_secs();
                        if secs != state.last_elapsed_sec {
                            state.last_elapsed_sec = secs;
                            should_notify = true;
                        }
                    }
                    if should_notify {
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
                            UiUpdate::StateChanged(st) => {
                                match &st {
                                    SessionState::Connected => {
                                        if state.connected_since.is_none() {
                                            state.connected_since = Some(Instant::now());
                                            state.last_elapsed_sec = 0;
                                        }
                                    }
                                    SessionState::Disconnected => {
                                        state.connected_since = None;
                                        state.last_elapsed_sec = 0;
                                    }
                                    _ => {}
                                }
                                if !is_brand_pane_activated(&st) {
                                    state.wifi_flow_phase = 0;
                                    state.wifi_flow_ticks = 0;
                                }
                                state.pane = next_pane_on_session_change(state.pane, &st);
                                state.state = st;
                            }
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
            pane: RightPane::SignIn,
            active_field: ActiveField::Username,
            password_visible: false,
            connected_since: None,
            last_elapsed_sec: 0,
            wifi_flow_phase: 0,
            wifi_flow_ticks: 0,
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

    fn cycle_field(&mut self) {
        self.active_field = match self.pane {
            RightPane::SignIn => match self.active_field {
                ActiveField::Username => ActiveField::Password,
                _ => ActiveField::Username,
            },
            RightPane::Diagnostics => match self.active_field {
                ActiveField::EsurfingUrl => ActiveField::WlanAcIp,
                ActiveField::WlanAcIp => ActiveField::WlanUserIp,
                _ => ActiveField::EsurfingUrl,
            },
            RightPane::Terminal => self.active_field,
        };
        self.active_input_mut().move_end();
        self.reset_cursor_blink();
    }

    fn trigger_connect(&mut self) {
        if self.username.text.trim().is_empty() || self.password.text.is_empty() {
            self.push_log("请输入账号和密码后再登录".to_string());
            self.pane = RightPane::Terminal;
            return;
        }
        self.save_config();
        self.pane = RightPane::Terminal;
        self.backend.send(AppCommand::Connect(ConnectRequest {
            username: self.username.text.clone(),
            password: self.password.text.clone(),
            auth_mode: self.auth_mode,
            esurfing_url: self.esurfing_url.text.clone(),
            wlanacip: self.wlanacip.text.clone(),
            wlanuserip: self.wlanuserip.text.clone(),
            enable_watchdog: self.enable_watchdog,
        }));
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

    let bounds = Bounds::centered(
        None,
        size(px(theme::WINDOW_WIDTH), px(theme::WINDOW_HEIGHT)),
        cx,
    );
    let state_for_view = state.clone();
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("3suRfing".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(14.0), px(14.0))),
            }),
            app_id: Some("3suRfing".to_string()),
            #[cfg(target_os = "linux")]
            window_decorations: Some(gpui::WindowDecorations::Client),
            ..Default::default()
        },
        move |_, cx| cx.new(|cx| MainView::new(state_for_view, cx)),
    )
    .detach_and_log_err(cx);
    cx.activate(true);
}

struct PaperInputSpec<'a> {
    id: &'static str,
    label: &'static str,
    placeholder: &'static str,
    icon_path: &'static str,
    input: &'a InputState,
    masked: bool,
    field: ActiveField,
    show_eye_toggle: bool,
    password_visible: bool,
}

struct DiagInputSpec<'a> {
    id: &'static str,
    label: &'static str,
    sublabel: &'static str,
    placeholder: &'static str,
    input: &'a InputState,
    field: ActiveField,
}

pub struct MainView {
    state: Entity<AppState>,
    focus_handle: FocusHandle,
    log_scroll: ScrollHandle,
    last_rendered_log_seq: Option<u64>,
    brand_fade: BrandFade,
}

impl Focusable for MainView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(target_os = "windows")]
fn render_windows_titlebar_row(brand: impl IntoElement, window_hovered: bool) -> impl IntoElement {
    let min_btn = div()
        .id("win-min")
        .window_control_area(WindowControlArea::Min)
        .w(px(45.0))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(theme::INK_PRIMARY))
        .text_size(px(13.0))
        .when(window_hovered, |el| {
            el.hover(|s| s.bg(rgb(theme::TITLEBAR_BTN_HOVER_BG)))
        })
        .child("—");

    let max_btn = div()
        .id("win-max")
        .window_control_area(WindowControlArea::Max)
        .w(px(45.0))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(theme::INK_PRIMARY))
        .text_size(px(12.0))
        .when(window_hovered, |el| {
            el.hover(|s| s.bg(rgb(theme::TITLEBAR_BTN_HOVER_BG)))
        })
        .child("□");

    let close_btn = div()
        .id("win-close")
        .window_control_area(WindowControlArea::Close)
        .w(px(45.0))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(theme::INK_PRIMARY))
        .text_size(px(14.0))
        .when(window_hovered, |el| {
            el.hover(|s| {
                s.bg(rgb(theme::TITLEBAR_CLOSE_HOVER_BG))
                    .text_color(rgb(theme::TITLEBAR_CLOSE_HOVER_FG))
            })
        })
        .child("×");

    div()
        .id("window-titlebar")
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(theme::TITLEBAR_HEIGHT))
        .flex_shrink_0()
        .bg(rgb(theme::TITLEBAR_BG))
        .border_b_1()
        .border_color(rgb(theme::WINDOW_BORDER))
        .child(
            div()
                .id("window-titlebar-drag")
                .window_control_area(WindowControlArea::Drag)
                .flex()
                .flex_1()
                .min_w_0()
                .flex_row()
                .items_center()
                .h_full()
                .child(
                    div()
                        .w(px(149.0))
                        .flex_shrink_0()
                        .pl(px(14.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(brand),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(theme::MONO_FONT)
                        .text_size(px(10.0))
                        .text_color(rgb(theme::INK_SECONDARY))
                        .child("CAMPUS NETWORK TERMINAL"),
                )
                .child(div().w(px(14.0)).flex_shrink_0()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .h_full()
                .child(min_btn)
                .child(max_btn)
                .child(close_btn),
        )
}

#[cfg(target_os = "linux")]
fn render_linux_titlebar_row(brand: impl IntoElement, window: &Window) -> impl IntoElement {
    let is_csd = matches!(
        window.window_decorations(),
        gpui::Decorations::Client { .. }
    );
    let controls = window.window_controls();
    let window_hovered = window.is_window_hovered();

    let mut right_controls = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .h_full();

    if is_csd {
        if controls.minimize {
            right_controls = right_controls.child(
                div()
                    .id("linux-min")
                    .w(px(45.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(theme::INK_PRIMARY))
                    .text_size(px(13.0))
                    .when(window_hovered, |el| {
                        el.hover(|s| s.bg(rgb(theme::TITLEBAR_BTN_HOVER_BG)))
                    })
                    .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                        window.minimize_window();
                    })
                    .child("—"),
            );
        }
        if controls.maximize {
            right_controls = right_controls.child(
                div()
                    .id("linux-max")
                    .w(px(45.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(theme::INK_PRIMARY))
                    .text_size(px(12.0))
                    .when(window_hovered, |el| {
                        el.hover(|s| s.bg(rgb(theme::TITLEBAR_BTN_HOVER_BG)))
                    })
                    .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                        window.zoom_window();
                    })
                    .child("□"),
            );
        }
        right_controls = right_controls.child(
            div()
                .id("linux-close")
                .w(px(45.0))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(theme::INK_PRIMARY))
                .text_size(px(14.0))
                .when(window_hovered, |el| {
                    el.hover(|s| {
                        s.bg(rgb(theme::TITLEBAR_CLOSE_HOVER_BG))
                            .text_color(rgb(theme::TITLEBAR_CLOSE_HOVER_FG))
                    })
                })
                .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                    window.remove_window();
                })
                .child("×"),
        );
    }

    div()
        .id("window-titlebar")
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(theme::TITLEBAR_HEIGHT))
        .flex_shrink_0()
        .bg(rgb(theme::TITLEBAR_BG))
        .border_b_1()
        .border_color(rgb(theme::WINDOW_BORDER))
        .child(
            div()
                .id("window-titlebar-drag")
                .flex()
                .flex_1()
                .min_w_0()
                .flex_row()
                .items_center()
                .h_full()
                .on_mouse_down(gpui::MouseButton::Left, move |ev, window, _| {
                    if ev.click_count == 2 && controls.maximize {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                })
                .on_mouse_down(gpui::MouseButton::Right, |ev, window, _| {
                    window.show_window_menu(ev.position);
                })
                .child(
                    div()
                        .w(px(149.0))
                        .flex_shrink_0()
                        .pl(px(14.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(brand),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(theme::MONO_FONT)
                        .text_size(px(10.0))
                        .text_color(rgb(theme::INK_SECONDARY))
                        .child("CAMPUS NETWORK TERMINAL"),
                )
                .child(div().w(px(14.0)).flex_shrink_0()),
        )
        .child(right_controls)
}

impl MainView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let log_scroll = ScrollHandle::new();
        log_scroll.scroll_to_bottom();
        let initial_activated = is_brand_pane_activated(&state.read(cx).state);
        Self {
            state,
            focus_handle: cx.focus_handle(),
            log_scroll,
            last_rendered_log_seq: None,
            brand_fade: BrandFade::new(initial_activated),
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
            "tab" => {
                self.state.update(cx, |state, cx| {
                    state.cycle_field();
                    cx.notify();
                });
                return;
            }
            "enter" => {
                let is_sign_in = self.state.read(cx).pane == RightPane::SignIn;
                if is_sign_in {
                    self.state.update(cx, |state, cx| {
                        state.trigger_connect();
                        cx.notify();
                    });
                }
                return;
            }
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

    fn render_titlebar(&self, window: &Window) -> impl IntoElement {
        let brand = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(px(23.0))
                    .h(px(23.0))
                    .bg(rgb(theme::YELLOW_ACCENT))
                    .border_1()
                    .border_color(rgb(theme::INK_PRIMARY))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path("icons/wifi.svg")
                            .size(px(15.0))
                            .text_color(rgb(theme::INK_PRIMARY)),
                    ),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::INK_PRIMARY))
                    .child("3SuRfing"),
            );

        #[cfg(target_os = "macos")]
        {
            let _ = window;
            div()
                .id("window-titlebar")
                .window_control_area(WindowControlArea::Drag)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .h(px(theme::TITLEBAR_HEIGHT))
                .flex_shrink_0()
                .bg(rgb(theme::TITLEBAR_BG))
                .border_b_1()
                .border_color(rgb(theme::WINDOW_BORDER))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .flex_row()
                        .items_center()
                        .pl(px(88.0))
                        .child(brand),
                )
                .child(
                    div()
                        .font_family(theme::MONO_FONT)
                        .text_size(px(10.0))
                        .text_color(rgb(theme::INK_SECONDARY))
                        .child("CAMPUS NETWORK TERMINAL"),
                )
                .child(div().flex_1())
        }

        #[cfg(target_os = "windows")]
        {
            render_windows_titlebar_row(brand, window.is_window_hovered())
        }

        #[cfg(target_os = "linux")]
        {
            render_linux_titlebar_row(brand, window)
        }
    }

    fn render_brand_pane(
        &self,
        session_state: &SessionState,
        wifi_flow_phase: u8,
        activation_t: f32,
    ) -> impl IntoElement {
        let t = activation_t.clamp(0.0, 1.0);
        let status_text = match session_state {
            SessionState::Connected => "校园网 · 已连接",
            SessionState::Connecting | SessionState::Cooldown { .. } => "校园网 · 连接中",
            SessionState::FatalError(_) => "校园网 · 异常",
            SessionState::Disconnected => "校园网 · 未连接",
        };
        let idle_dot = match session_state {
            SessionState::FatalError(_) => theme::STATUS_ERROR,
            _ => theme::YELLOW_ACCENT,
        };
        let panel_bg = lerp_rgb(theme::BRAND_BG, theme::YELLOW_ACCENT, t);
        let label_color = lerp_rgb(theme::YELLOW_ACCENT, theme::INK_PRIMARY, t);
        let title_color = lerp_rgb(theme::BRAND_TEXT_PRIMARY, theme::INK_PRIMARY, t);
        let meta_color = lerp_rgb(theme::BRAND_TEXT_MUTED, theme::YELLOW_TEXT_MUTED, t);
        let divider_color = lerp_rgb(theme::BRAND_DIVIDER, theme::INK_PRIMARY, t);
        let dot_color = lerp_rgb(idle_dot, theme::INK_PRIMARY, t);

        let mut hero = div().relative().w(px(384.0)).h(px(310.0));
        if t < 1.0 {
            hero = hero.child(
                div()
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .size_full()
                    .opacity(1.0 - t)
                    .child(img("hero_isometric.svg").size_full()),
            );
        }
        if t > 0.0 {
            hero = hero.child(
                div()
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .size_full()
                    .opacity(t)
                    .child(img("hero_isometric_active.svg").size_full()),
            );
            let opacities = wifi_arc_opacities(wifi_flow_phase);
            for (path, opacity) in [
                ("icons/hero-wifi-arc-1.svg", opacities[0]),
                ("icons/hero-wifi-arc-2.svg", opacities[1]),
                ("icons/hero-wifi-arc-3.svg", opacities[2]),
            ] {
                if opacity <= 0.0 {
                    continue;
                }
                hero = hero.child(
                    div()
                        .absolute()
                        .top(px(0.0))
                        .left(px(0.0))
                        .size_full()
                        .child(
                            svg()
                                .path(path)
                                .size_full()
                                .text_color(rgb(theme::INK_PRIMARY))
                                .opacity(t),
                        ),
                );
            }
        }

        hero = hero.child(
            div()
                .absolute()
                .left(px(58.0))
                .bottom(px(11.0))
                .font_family(theme::MONO_FONT)
                .text_size(px(10.0))
                .text_color(rgb(meta_color))
                .child("Copyright YeeNg 2026"),
        );

        div()
            .w(px(theme::BRAND_PANE_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(panel_bg))
            .px(px(35.0))
            .pt(px(42.0))
            .pb(px(22.0))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .font_family(theme::MONO_FONT)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(label_color))
                            .child("NETWORK ACCESS"),
                    )
                    .child(
                        div()
                            .text_size(px(48.0))
                            .font_weight(FontWeight::BOLD)
                            .line_height(px(52.0))
                            .text_color(rgb(title_color))
                            .child("3SURFING"),
                    ),
            )
            .child(hero)
            .child(
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(rgb(divider_color))
                    .pt(px(12.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(rgb(dot_color)),
                            )
                            .child(
                                div()
                                    .font_family(theme::MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(rgb(title_color))
                                    .child(status_text),
                            ),
                    )
                    .child(
                        div()
                            .font_family(theme::MONO_FONT)
                            .text_size(px(10.0))
                            .text_color(rgb(meta_color))
                            .child("FIG. 01 / Y33-N9"),
                    ),
            )
    }

    fn render_paper_input(
        &self,
        spec: PaperInputSpec<'_>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let PaperInputSpec {
            id,
            label,
            placeholder,
            icon_path,
            input,
            masked,
            field,
            show_eye_toggle,
            password_visible,
        } = spec;
        let st = self.state.read(cx);
        let focused = st.active_field == field;
        let cursor_visible = st.cursor_visible;
        let border_color = if focused {
            theme::INK_PRIMARY
        } else {
            theme::INPUT_BORDER
        };
        let caret_color = if focused && cursor_visible {
            theme::INK_PRIMARY
        } else {
            theme::SURFACE_BG
        };
        let caret = div().w(px(1.5)).h(px(16.0)).bg(rgb(caret_color));

        let mut text_row = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .text_size(px(14.0));
        if input.text.is_empty() {
            if focused {
                text_row = text_row.child(caret);
            }
            text_row = text_row.child(div().text_color(rgb(theme::INK_MUTED)).child(placeholder));
        } else {
            let (before, after) = input.split_display(masked);
            text_row = text_row
                .text_color(rgb(theme::INK_PRIMARY))
                .child(SharedString::from(before));
            if focused {
                text_row = text_row.child(caret);
            }
            text_row = text_row.child(SharedString::from(after));
        }

        let mut box_row = div()
            .id(id)
            .w_full()
            .h(px(48.0))
            .px(px(theme::CARD_INNER_PX))
            .bg(rgb(theme::SURFACE_BG))
            .border_1()
            .border_color(rgb(border_color))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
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
            .child(
                svg()
                    .path(icon_path)
                    .size(px(18.0))
                    .flex_shrink_0()
                    .text_color(rgb(theme::INK_SECONDARY)),
            )
            .child(text_row);

        if show_eye_toggle {
            let eye_icon = if password_visible {
                "icons/eye-off.svg"
            } else {
                "icons/eye.svg"
            };
            box_row = box_row.child(
                div()
                    .id("btn-toggle-password")
                    .w(px(32.0))
                    .h(px(32.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.state.update(cx, |state, cx| {
                            state.password_visible = !state.password_visible;
                            cx.notify();
                        });
                    }))
                    .child(
                        svg()
                            .path(eye_icon)
                            .size(px(18.0))
                            .text_color(rgb(theme::INK_PRIMARY)),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(7.0))
            .w_full()
            .child(
                div()
                    .font_family(theme::MONO_FONT)
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme::INK_PRIMARY))
                    .child(label),
            )
            .child(box_row)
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
            .px(px(8.0))
            .py(px(4.0))
            .bg(rgb(if active {
                theme::INK_PRIMARY
            } else {
                theme::SURFACE_BG
            }))
            .border_1()
            .border_color(rgb(if active {
                theme::INK_PRIMARY
            } else {
                theme::CARD_BORDER
            }))
            .font_family(theme::MONO_FONT)
            .text_size(px(11.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(if active {
                theme::YELLOW_ACCENT
            } else {
                theme::INK_SECONDARY
            }))
            .cursor_pointer()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.state.update(cx, |state, cx| {
                    state.auth_mode = mode;
                    cx.notify();
                });
            }))
            .child(label)
    }

    fn render_inline_diag_input(
        &self,
        spec: DiagInputSpec<'_>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let DiagInputSpec {
            id,
            label,
            sublabel,
            placeholder,
            input,
            field,
        } = spec;
        let st = self.state.read(cx);
        let focused = st.active_field == field;
        let cursor_visible = st.cursor_visible;
        let caret_color = if focused && cursor_visible {
            theme::INK_PRIMARY
        } else {
            theme::SURFACE_BG
        };
        let caret = div().w(px(1.5)).h(px(14.0)).bg(rgb(caret_color));

        let mut value_row = div()
            .flex()
            .flex_row()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .font_family(theme::MONO_FONT)
            .text_size(px(12.0));
        if input.text.is_empty() {
            if focused {
                value_row = value_row.child(caret);
            }
            value_row = value_row.child(div().text_color(rgb(theme::INK_MUTED)).child(placeholder));
        } else {
            let (before, after) = input.split_display(false);
            value_row = value_row
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::INK_PRIMARY))
                .child(SharedString::from(before));
            if focused {
                value_row = value_row.child(caret);
            }
            value_row = value_row.child(SharedString::from(after));
        }

        div()
            .id(id)
            .flex()
            .flex_col()
            .gap(px(2.0))
            .flex_1()
            .min_w_0()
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
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_family(theme::MONO_FONT)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::INK_PRIMARY))
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(rgb(theme::INK_SECONDARY))
                            .child(sublabel),
                    ),
            )
            .child(value_row)
    }

    fn render_sign_in_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.state.read(cx);
        let username = st.username.clone();
        let password = st.password.clone();
        let auth_mode = st.auth_mode;
        let save_password = st.save_password;
        let password_visible = st.password_visible;

        let checkbox = div()
            .w(px(12.0))
            .h(px(12.0))
            .bg(rgb(if save_password {
                theme::INK_PRIMARY
            } else {
                theme::SURFACE_BG
            }))
            .border_1()
            .border_color(rgb(theme::INK_PRIMARY))
            .flex()
            .items_center()
            .justify_center()
            .when(save_password, |el| {
                el.child(div().w(px(6.0)).h(px(6.0)).bg(rgb(theme::YELLOW_ACCENT)))
            });

        div()
            .flex_1()
            .h_full()
            .bg(rgb(theme::PAPER_BG))
            .flex()
            .justify_center()
            .pt(px(theme::PANE_TOP_PADDING))
            .pb(px(theme::PANE_BOTTOM_PADDING))
            .child(
                div()
                    .w(px(theme::CONTENT_COLUMN_WIDTH))
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(theme::PANE_HEADER_GAP))
                            .child(render_pane_header(
                                "01 / NETWORK ACCESS",
                                "登录校园网",
                                "使用校园网账号接入网络",
                                None,
                            ))
                            // Credentials
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(14.0))
                                    .child(self.render_paper_input(
                                        PaperInputSpec {
                                            id: "input-user",
                                            label: "校园网账号",
                                            placeholder: "请输入校园网账号",
                                            icon_path: "icons/user.svg",
                                            input: &username,
                                            masked: false,
                                            field: ActiveField::Username,
                                            show_eye_toggle: false,
                                            password_visible: false,
                                        },
                                        cx,
                                    ))
                                    .child(self.render_paper_input(
                                        PaperInputSpec {
                                            id: "input-pass",
                                            label: "密码",
                                            placeholder: "请输入密码",
                                            icon_path: "icons/lock.svg",
                                            input: &password,
                                            masked: !password_visible,
                                            field: ActiveField::Password,
                                            show_eye_toggle: true,
                                            password_visible,
                                        },
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(28.0))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(4.0))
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
                                                    .id("toggle-save")
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|view, _, _, cx| {
                                                        view.state.update(cx, |state, cx| {
                                                            state.save_password =
                                                                !state.save_password;
                                                            state.save_config();
                                                            cx.notify();
                                                        });
                                                    }))
                                                    .child(checkbox)
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(rgb(theme::INK_PRIMARY))
                                                            .child("记住密码"),
                                                    ),
                                            ),
                                    ),
                            )
                            // Primary + Secondary buttons
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("btn-connect")
                                            .w_full()
                                            .h(px(48.0))
                                            .px(px(theme::CARD_INNER_PX))
                                            .bg(rgb(theme::YELLOW_ACCENT))
                                            .border_1()
                                            .border_color(rgb(theme::INK_PRIMARY))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .cursor_pointer()
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                view.state.update(cx, |state, cx| {
                                                    state.trigger_connect();
                                                    cx.notify();
                                                });
                                            }))
                                            .child(render_tight_label(
                                                "连接校园网",
                                                15.0,
                                                FontWeight::SEMIBOLD,
                                                theme::INK_PRIMARY,
                                                -0.6,
                                            ))
                                            .child(
                                                svg()
                                                    .path("icons/arrow-right.svg")
                                                    .size(px(17.0))
                                                    .text_color(rgb(theme::INK_PRIMARY)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-diagnostics")
                                            .w_full()
                                            .h(px(44.0))
                                            .px(px(theme::CARD_INNER_PX))
                                            .bg(rgb(theme::PAPER_BG))
                                            .border_1()
                                            .border_color(rgb(theme::OUTLINE_BORDER))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                view.state.update(cx, |state, cx| {
                                                    state.pane = RightPane::Diagnostics;
                                                    state.active_field = ActiveField::EsurfingUrl;
                                                    state.reset_cursor_blink();
                                                    cx.notify();
                                                });
                                            }))
                                            .child(render_tight_label(
                                                "网络与诊断设置",
                                                14.5,
                                                FontWeight::SEMIBOLD,
                                                theme::INK_PRIMARY,
                                                -0.6,
                                            )),
                                    ),
                            ),
                    )
                    // Bottom portal-detect row
                    .child(
                        div()
                            .id("row-detect-help")
                            .w_full()
                            .flex_shrink_0()
                            .border_t_1()
                            .border_color(rgb(theme::CARD_BORDER))
                            .pt(px(14.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.state.update(cx, |state, cx| {
                                    state.backend.send(AppCommand::DetectPortal);
                                    state.pane = RightPane::Diagnostics;
                                    state.active_field = ActiveField::EsurfingUrl;
                                    state.reset_cursor_blink();
                                    cx.notify();
                                });
                            }))
                            .child(
                                div()
                                    .w(px(42.0))
                                    .h(px(42.0))
                                    .flex_shrink_0()
                                    .bg(rgb(theme::HELP_TILE_BG))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        svg()
                                            .path("icons/headset.svg")
                                            .size(px(20.0))
                                            .text_color(rgb(theme::INK_PRIMARY)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::INK_PRIMARY))
                                            .child("无法连接或未检测到门户？"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(rgb(theme::INK_SECONDARY))
                                            .child("自动探测门户地址与 IP"),
                                    ),
                            )
                            .child(
                                svg()
                                    .path("icons/chevron-right.svg")
                                    .size(px(18.0))
                                    .text_color(rgb(theme::INK_PRIMARY)),
                            ),
                    ),
            )
    }

    fn render_diagnostics_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.state.read(cx);
        let enable_watchdog = st.enable_watchdog;
        let autostart = st.autostart;
        let esurfing_url = st.esurfing_url.clone();
        let wlanacip = st.wlanacip.clone();
        let wlanuserip = st.wlanuserip.clone();

        let portal_border = if st.active_field == ActiveField::EsurfingUrl {
            theme::INK_PRIMARY
        } else {
            theme::CARD_BORDER
        };
        let ip_border = if matches!(
            st.active_field,
            ActiveField::WlanAcIp | ActiveField::WlanUserIp
        ) {
            theme::INK_PRIMARY
        } else {
            theme::CARD_BORDER
        };

        div()
            .flex_1()
            .h_full()
            .bg(rgb(theme::PAPER_BG))
            .flex()
            .justify_center()
            .pt(px(theme::PANE_TOP_PADDING))
            .pb(px(theme::PANE_BOTTOM_PADDING))
            .child(
                div()
                    .w(px(theme::CONTENT_COLUMN_WIDTH))
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(theme::PANE_HEADER_GAP))
                            .child(render_pane_header(
                                "02 / DIAGNOSTICS",
                                "网络与诊断设置",
                                "配置门户参数、断网重连与开机自启",
                                None,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    // Row 1: Watchdog
                                    .child(
                                        div()
                                            .id("toggle-watchdog")
                                            .w_full()
                                            .h(px(54.0))
                                            .px(px(theme::CARD_INNER_PX))
                                            .bg(rgb(theme::SURFACE_BG))
                                            .border_1()
                                            .border_color(rgb(theme::CARD_BORDER))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .cursor_pointer()
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                view.state.update(cx, |state, cx| {
                                                    state.enable_watchdog = !state.enable_watchdog;
                                                    state.save_config();
                                                    cx.notify();
                                                });
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .child(
                                                        div()
                                                            .font_family(theme::MONO_FONT)
                                                            .text_size(px(11.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(rgb(theme::INK_PRIMARY))
                                                            .child("断网看门狗"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(rgb(theme::INK_SECONDARY))
                                                            .child(
                                                                "校园网掉线后自动重连并维持心跳",
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(if enable_watchdog {
                                                        theme::INK_PRIMARY
                                                    } else {
                                                        theme::INK_MUTED
                                                    }))
                                                    .child(if enable_watchdog {
                                                        "已开启"
                                                    } else {
                                                        "已关闭"
                                                    }),
                                            ),
                                    )
                                    // Row 2: Launch at startup
                                    .child(
                                        div()
                                            .id("toggle-autostart")
                                            .w_full()
                                            .h(px(54.0))
                                            .px(px(theme::CARD_INNER_PX))
                                            .bg(rgb(theme::SURFACE_BG))
                                            .border_1()
                                            .border_color(rgb(theme::CARD_BORDER))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .cursor_pointer()
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                view.state.update(cx, |state, cx| {
                                                    state.toggle_autostart(cx);
                                                });
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .child(
                                                        div()
                                                            .font_family(theme::MONO_FONT)
                                                            .text_size(px(11.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(rgb(theme::INK_PRIMARY))
                                                            .child("开机自启"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(rgb(theme::INK_SECONDARY))
                                                            .child("随系统启动并驻留托盘"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(if autostart {
                                                        theme::INK_PRIMARY
                                                    } else {
                                                        theme::INK_MUTED
                                                    }))
                                                    .child(if autostart {
                                                        "已开启"
                                                    } else {
                                                        "已关闭"
                                                    }),
                                            ),
                                    )
                                    // Row 3: Portal Host (editable)
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(54.0))
                                            .px(px(theme::CARD_INNER_PX))
                                            .bg(rgb(theme::SURFACE_BG))
                                            .border_1()
                                            .border_color(rgb(portal_border))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .child(self.render_inline_diag_input(
                                                DiagInputSpec {
                                                    id: "input-portal",
                                                    label: "门户地址",
                                                    sublabel: "esurfingurl",
                                                    placeholder: "自动探测",
                                                    input: &esurfing_url,
                                                    field: ActiveField::EsurfingUrl,
                                                },
                                                cx,
                                            )),
                                    )
                                    // Row 4: AC IP / USER IP (editable 2-column)
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(54.0))
                                            .px(px(theme::CARD_INNER_PX))
                                            .bg(rgb(theme::SURFACE_BG))
                                            .border_1()
                                            .border_color(rgb(ip_border))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(12.0))
                                            .child(self.render_inline_diag_input(
                                                DiagInputSpec {
                                                    id: "input-acip",
                                                    label: "AC IP",
                                                    sublabel: "wlanacip",
                                                    placeholder: "自动",
                                                    input: &wlanacip,
                                                    field: ActiveField::WlanAcIp,
                                                },
                                                cx,
                                            ))
                                            .child(
                                                div()
                                                    .w(px(1.0))
                                                    .h(px(28.0))
                                                    .bg(rgb(theme::CARD_BORDER)),
                                            )
                                            .child(self.render_inline_diag_input(
                                                DiagInputSpec {
                                                    id: "input-userip",
                                                    label: "用户 IP",
                                                    sublabel: "wlanuserip",
                                                    placeholder: "自动",
                                                    input: &wlanuserip,
                                                    field: ActiveField::WlanUserIp,
                                                },
                                                cx,
                                            )),
                                    ),
                            ),
                    )
                    // Footer actions
                    .child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .border_t_1()
                            .border_color(rgb(theme::CARD_BORDER))
                            .pt(px(14.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .id("btn-detect")
                                    .w(px(140.0))
                                    .h(px(42.0))
                                    .bg(rgb(theme::SURFACE_BG))
                                    .border_1()
                                    .border_color(rgb(theme::OUTLINE_BORDER))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.state.update(cx, |state, cx| {
                                            state.backend.send(AppCommand::DetectPortal);
                                            cx.notify();
                                        });
                                    }))
                                    .child(render_tight_label(
                                        "自动探测门户",
                                        13.5,
                                        FontWeight::SEMIBOLD,
                                        theme::INK_PRIMARY,
                                        -0.5,
                                    )),
                            )
                            .child(
                                div()
                                    .id("btn-done")
                                    .w(px(116.0))
                                    .h(px(42.0))
                                    .bg(rgb(theme::YELLOW_ACCENT))
                                    .border_1()
                                    .border_color(rgb(theme::YELLOW_DONE_BORDER))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.state.update(cx, |state, cx| {
                                            state.save_config();
                                            state.pane = RightPane::SignIn;
                                            state.active_field = ActiveField::Username;
                                            state.reset_cursor_blink();
                                            cx.notify();
                                        });
                                    }))
                                    .child(render_tight_label(
                                        "保存并返回",
                                        13.5,
                                        FontWeight::SEMIBOLD,
                                        theme::INK_PRIMARY,
                                        -0.5,
                                    )),
                            ),
                    ),
            )
    }

    fn render_terminal_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.state.read(cx);
        let session_state = st.state.clone();
        let enable_watchdog = st.enable_watchdog;
        let auth_mode_str = match st.auth_mode {
            AuthMode::Auto => "auto",
            AuthMode::Student => "student",
            AuthMode::Teacher => "teacher",
        };
        let elapsed_str = st
            .connected_since
            .map(|t| format_elapsed(t.elapsed()))
            .unwrap_or_else(|| "00:00".to_string());
        let logs: Vec<String> = st.logs.iter().cloned().collect();

        let (badge_text, badge_color, heading, subtitle, status_line, is_active): (
            String,
            u32,
            &'static str,
            String,
            &'static str,
            bool,
        ) = match &session_state {
            SessionState::Connected => (
                "已连接".into(),
                theme::YELLOW_ACCENT,
                "已连接校园网",
                if enable_watchdog {
                    "校园网在线 · 看门狗已开启".into()
                } else {
                    "校园网在线 · 会话已建立".into()
                },
                "状态 / 已连接",
                true,
            ),
            SessionState::Connecting => (
                "连接中".into(),
                theme::YELLOW_ACCENT,
                "正在连接...",
                "正在与校园网门户协商认证".into(),
                "状态 / 连接中",
                true,
            ),
            SessionState::Cooldown { seconds } => (
                format!("冷却 {seconds}s"),
                theme::YELLOW_ACCENT,
                "等待重连...",
                format!("将在 {seconds} 秒后自动重试"),
                "状态 / 冷却中",
                true,
            ),
            SessionState::FatalError(_) => (
                "异常".into(),
                theme::STATUS_ERROR,
                "连接失败",
                "认证未通过，详见下方连接日志".into(),
                "状态 / 连接失败",
                false,
            ),
            SessionState::Disconnected => (
                "未连接".into(),
                theme::YELLOW_ACCENT,
                "已断开连接",
                "校园网空闲".into(),
                "状态 / 未连接",
                false,
            ),
        };

        let mut log_viewport = div()
            .id("log-panel")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(14.0))
            .gap(px(6.0))
            .overflow_y_scroll()
            .track_scroll(&self.log_scroll)
            .font_family(theme::MONO_FONT)
            .text_size(px(12.0))
            .child(
                div()
                    .flex_shrink_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::INK_PRIMARY))
                    .child(format!("$ 3surfing connect --mode {auth_mode_str}")),
            );

        for line in logs {
            log_viewport = log_viewport.child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .text_color(rgb(theme::INK_PRIMARY))
                    .child(line),
            );
        }

        log_viewport = log_viewport.child(
            div()
                .flex_shrink_0()
                .text_color(rgb(theme::INK_MUTED))
                .child("campus@3surfing:~$ _"),
        );

        let status_badge = div()
            .px(px(8.0))
            .py(px(3.0))
            .bg(rgb(theme::INK_PRIMARY))
            .font_family(theme::MONO_FONT)
            .text_size(px(10.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(badge_color))
            .child(badge_text)
            .into_any_element();

        div()
            .flex_1()
            .h_full()
            .bg(rgb(theme::PAPER_BG))
            .flex()
            .justify_center()
            .pt(px(theme::PANE_TOP_PADDING))
            .pb(px(theme::PANE_BOTTOM_PADDING))
            .child(
                div()
                    .w(px(theme::CONTENT_COLUMN_WIDTH))
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .w_full()
                            .flex_1()
                            .min_h_0()
                            .pb(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(theme::PANE_HEADER_GAP))
                            .child(render_pane_header(
                                "03 / SESSION TERMINAL",
                                heading,
                                subtitle,
                                Some(status_badge),
                            ))
                            // Calm paper terminal box with industrial dark header
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .bg(rgb(theme::SURFACE_BG))
                                    .border_1()
                                    .border_color(rgb(theme::CARD_BORDER))
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(36.0))
                                            .flex_shrink_0()
                                            .bg(rgb(theme::INK_PRIMARY))
                                            .px(px(theme::CARD_INNER_PX))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .font_family(theme::MONO_FONT)
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(theme::YELLOW_ACCENT))
                                                    .child("连接日志"),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .font_family(theme::MONO_FONT)
                                                            .text_size(px(10.0))
                                                            .text_color(rgb(theme::YELLOW_ELAPSED))
                                                            .child(format!("在线 {elapsed_str}")),
                                                    )
                                                    .child(
                                                        div()
                                                            .font_family(theme::MONO_FONT)
                                                            .text_size(px(10.0))
                                                            .text_color(rgb(theme::YELLOW_ELAPSED))
                                                            .child("·"),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("btn-copy-logs")
                                                            .cursor_pointer()
                                                            .font_family(theme::MONO_FONT)
                                                            .text_size(px(10.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(rgb(theme::YELLOW_ACCENT))
                                                            .on_click(cx.listener(
                                                                |view, _, _, cx| {
                                                                    let all_logs = view
                                                                        .state
                                                                        .read(cx)
                                                                        .logs
                                                                        .iter()
                                                                        .cloned()
                                                                        .collect::<Vec<_>>()
                                                                        .join("\n");
                                                                    cx.write_to_clipboard(
                                                                        gpui::ClipboardItem::new_string(
                                                                            all_logs,
                                                                        ),
                                                                    );
                                                                    view.state.update(
                                                                        cx,
                                                                        |state, cx| {
                                                                            state.push_log(
                                                                                "已复制运行日志到剪贴板"
                                                                                    .to_string(),
                                                                            );
                                                                            cx.notify();
                                                                        },
                                                                    );
                                                                },
                                                            ))
                                                            .child("复制日志"),
                                                    ),
                                            ),
                                    )
                                    .child(log_viewport),
                            ),
                    )
                    // Footer
                    .child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .border_t_1()
                            .border_color(rgb(theme::CARD_BORDER))
                            .pt(px(14.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_family(theme::MONO_FONT)
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme::INK_PRIMARY))
                                    .child(status_line),
                            )
                            .child(
                                div()
                                    .id("btn-disconnect")
                                    .h(px(42.0))
                                    .px(px(20.0))
                                    .bg(rgb(theme::INK_PRIMARY))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.state.update(cx, |state, cx| {
                                            if is_active {
                                                state.backend.send(AppCommand::Disconnect);
                                                state.connected_since = None;
                                                state.last_elapsed_sec = 0;
                                            }
                                            state.pane = RightPane::SignIn;
                                            state.active_field = ActiveField::Username;
                                            state.reset_cursor_blink();
                                            cx.notify();
                                        });
                                    }))
                                    .child(render_tight_label(
                                        if is_active {
                                            "断开并下线"
                                        } else {
                                            "返回登录"
                                        },
                                        13.5,
                                        FontWeight::SEMIBOLD,
                                        if is_active {
                                            theme::STATUS_ERROR
                                        } else {
                                            theme::YELLOW_ACCENT
                                        },
                                        -0.5,
                                    )),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (pane, session_state, wifi_flow_phase, log_seq) = {
            let st = self.state.read(cx);
            (st.pane, st.state.clone(), st.wifi_flow_phase, st.log_seq)
        };

        let now = Instant::now();
        self.brand_fade
            .set_target(is_brand_pane_activated(&session_state), now);
        let (activation_t, animating) = self.brand_fade.value_at(now);
        if animating {
            window.request_animation_frame();
        }

        if pane == RightPane::Terminal && self.last_rendered_log_seq != Some(log_seq) {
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

        let right_pane = match pane {
            RightPane::SignIn => self.render_sign_in_pane(cx).into_any_element(),
            RightPane::Diagnostics => self.render_diagnostics_pane(cx).into_any_element(),
            RightPane::Terminal => self.render_terminal_pane(cx).into_any_element(),
        };

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(theme::PAPER_BG))
            .border_1()
            .border_color(rgb(theme::WINDOW_BORDER))
            .child(self.render_titlebar(window))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.render_brand_pane(&session_state, wifi_flow_phase, activation_t))
                    .child(right_pane),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use core_auth::watchdog::SessionState;
    use gpui::px;

    use super::{
        BRAND_FADE_DURATION, BrandFade, InputState, RightPane, ease_in_out_cubic, format_elapsed,
        is_brand_pane_activated, is_log_scroll_at_bottom, lerp_rgb, next_pane_on_session_change,
        wifi_arc_opacities, wifi_flow_step_ticks,
    };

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

    #[test]
    fn pane_transitions_follow_session_state() {
        assert_eq!(
            next_pane_on_session_change(RightPane::SignIn, &SessionState::Connecting),
            RightPane::Terminal
        );
        assert_eq!(
            next_pane_on_session_change(RightPane::SignIn, &SessionState::Connected),
            RightPane::Terminal
        );
        assert_eq!(
            next_pane_on_session_change(
                RightPane::Diagnostics,
                &SessionState::Cooldown { seconds: 15 }
            ),
            RightPane::Terminal
        );
        assert_eq!(
            next_pane_on_session_change(RightPane::Terminal, &SessionState::Disconnected),
            RightPane::SignIn
        );
        assert_eq!(
            next_pane_on_session_change(RightPane::Diagnostics, &SessionState::Disconnected),
            RightPane::Diagnostics
        );
        assert_eq!(
            next_pane_on_session_change(RightPane::SignIn, &SessionState::FatalError("err".into())),
            RightPane::Terminal
        );
    }

    #[test]
    fn elapsed_duration_formats_mm_ss() {
        assert_eq!(format_elapsed(Duration::from_secs(0)), "00:00");
        assert_eq!(format_elapsed(Duration::from_secs(42)), "00:42");
        assert_eq!(format_elapsed(Duration::from_secs(125)), "02:05");
        assert_eq!(format_elapsed(Duration::from_secs(3661)), "61:01");
    }

    #[test]
    fn brand_pane_activation_and_wifi_flow_cadence_follow_session_state() {
        assert!(!is_brand_pane_activated(&SessionState::Disconnected));
        assert!(!is_brand_pane_activated(&SessionState::FatalError(
            "fail".into()
        )));
        assert!(is_brand_pane_activated(&SessionState::Connecting));
        assert!(is_brand_pane_activated(&SessionState::Cooldown {
            seconds: 10
        }));
        assert!(is_brand_pane_activated(&SessionState::Connected));

        assert_eq!(wifi_flow_step_ticks(&SessionState::Disconnected), None);
        assert_eq!(
            wifi_flow_step_ticks(&SessionState::FatalError("fail".into())),
            None
        );
        assert_eq!(wifi_flow_step_ticks(&SessionState::Connecting), Some(2));
        assert_eq!(
            wifi_flow_step_ticks(&SessionState::Cooldown { seconds: 5 }),
            Some(2)
        );
        assert_eq!(wifi_flow_step_ticks(&SessionState::Connected), Some(5));

        assert_eq!(wifi_arc_opacities(0), [0.0, 0.0, 0.0]);
        assert_eq!(wifi_arc_opacities(1), [1.0, 0.0, 0.0]);
        assert_eq!(wifi_arc_opacities(2), [1.0, 1.0, 0.0]);
        assert_eq!(wifi_arc_opacities(3), [1.0, 1.0, 1.0]);
        assert_eq!(wifi_arc_opacities(4), wifi_arc_opacities(0));
    }

    #[test]
    fn brand_fade_interpolates_colors_and_reverses_mid_flight() {
        assert_eq!(lerp_rgb(0x000000, 0xffffff, 0.0), 0x000000);
        assert_eq!(lerp_rgb(0x000000, 0xffffff, 1.0), 0xffffff);
        assert_eq!(lerp_rgb(0x1c1e1a, 0xf4ec41, 0.0), 0x1c1e1a);
        assert_eq!(lerp_rgb(0x1c1e1a, 0xf4ec41, 1.0), 0xf4ec41);
        assert_eq!(lerp_rgb(0x000000, 0x646464, 0.5), 0x323232);

        assert!((ease_in_out_cubic(0.0) - 0.0).abs() < f32::EPSILON);
        assert!((ease_in_out_cubic(0.5) - 0.5).abs() < f32::EPSILON);
        assert!((ease_in_out_cubic(1.0) - 1.0).abs() < f32::EPSILON);

        let t0 = Instant::now();
        let mut fade = BrandFade::new(false);
        assert_eq!(fade.value_at(t0), (0.0, false));

        fade.set_target(true, t0);
        let (mid, animating) = fade.value_at(t0 + BRAND_FADE_DURATION / 2);
        assert!(animating);
        assert!((mid - 0.5).abs() < 0.02);

        // Reversing mid-flight starts smoothly from the current value instead of jumping.
        let t_rev = t0 + BRAND_FADE_DURATION / 2;
        fade.set_target(false, t_rev);
        let (at_rev, animating_rev) = fade.value_at(t_rev);
        assert!(animating_rev);
        assert!((at_rev - mid).abs() < 0.01);

        let (done, animating_done) = fade.value_at(t_rev + BRAND_FADE_DURATION);
        assert_eq!((done, animating_done), (0.0, false));
    }
}
