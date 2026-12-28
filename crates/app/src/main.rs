mod backend;
mod platform;
mod ui;

use std::sync::Arc;

use gpui::{App, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;
use tray_icon::menu::{Menu, MenuItem};
use tray_icon::{Icon, TrayIconBuilder};

use backend::BackendHandle;
use ui::MainView;

fn build_tray_icon() -> Option<(tray_icon::TrayIcon, String, String)> {
    let menu = Menu::new();
    let show_item = MenuItem::new("显示窗口", true, None);
    let quit_item = MenuItem::new("退出并下线", true, None);
    let show_id = show_item.id().0.clone();
    let quit_id = quit_item.id().0.clone();
    menu.append(&show_item).ok()?;
    menu.append(&quit_item).ok()?;

    let icon = Icon::from_rgba(vec![200u8; 16 * 16 * 4], 16, 16).ok()?;
    let tray = TrayIconBuilder::new()
        .with_tooltip("3suRfing")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .build()
        .ok()?;
    Some((tray, show_id, quit_id))
}

struct TrayHolder(#[allow(dead_code)] Option<tray_icon::TrayIcon>);
impl gpui::Global for TrayHolder {}

fn main() {
    let (backend, ui_rx) = BackendHandle::spawn();
    let backend = Arc::new(backend);
    let backend_for_quit = Arc::clone(&backend);

    application().run(move |cx: &mut App| {
        let (tray_guard, show_id, quit_id) = match build_tray_icon() {
            Some((tray, s, q)) => (Some(tray), s, q),
            None => (None, String::new(), String::new()),
        };
        cx.set_global(TrayHolder(tray_guard));

        cx.on_app_quit(move |_cx| {
            let b = Arc::clone(&backend_for_quit);
            async move {
                b.shutdown_and_logout();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(520.0), px(640.0)), cx);
        let backend_for_view = Arc::clone(&backend);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_, cx| cx.new(|cx| MainView::new(backend_for_view, ui_rx, show_id, quit_id, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
