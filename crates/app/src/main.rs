#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod assets;
mod backend;
mod platform;
mod theme;
mod ui;

use std::sync::Arc;

use gpui::{App, Entity, QuitMode, prelude::*};
use gpui_platform::application;
use tray_icon::menu::{Menu, MenuItem};
use tray_icon::{Icon, TrayIconBuilder};

use backend::BackendHandle;
use ui::AppState;

const TRAY_ICON_BYTES: &[u8] = include_bytes!("../../../assets/yeeng.ico");
const TRAY_ICON_SIZE: u32 = 32;

pub(crate) fn decode_tray_icon_rgba() -> Result<(Vec<u8>, u32, u32), String> {
    let img = image::load_from_memory_with_format(TRAY_ICON_BYTES, image::ImageFormat::Ico)
        .map_err(|e| format!("failed to decode tray icon ICO: {e}"))?;
    let resized = img
        .resize_exact(
            TRAY_ICON_SIZE,
            TRAY_ICON_SIZE,
            image::imageops::FilterType::Lanczos3,
        )
        .to_rgba8();
    Ok((resized.into_raw(), TRAY_ICON_SIZE, TRAY_ICON_SIZE))
}

fn build_tray_icon() -> Option<(tray_icon::TrayIcon, String, String)> {
    let menu = Menu::new();
    let show_item = MenuItem::new("显示窗口", true, None);
    let quit_item = MenuItem::new("退出并下线", true, None);
    let show_id = show_item.id().0.clone();
    let quit_id = quit_item.id().0.clone();
    menu.append(&show_item).ok()?;
    menu.append(&quit_item).ok()?;

    let (rgba, w, h) = decode_tray_icon_rgba().ok()?;
    #[cfg(target_os = "macos")]
    let icon = Icon::from_rgba_with_scale(rgba, w, h, 2.0).ok()?;
    #[cfg(not(target_os = "macos"))]
    let icon = Icon::from_rgba(rgba, w, h).ok()?;

    let builder = TrayIconBuilder::new()
        .with_tooltip("3suRfing")
        .with_icon(icon)
        .with_menu(Box::new(menu));
    #[cfg(target_os = "windows")]
    let builder = builder.with_menu_on_left_click(false);

    let tray = builder.build().ok()?;
    Some((tray, show_id, quit_id))
}

struct TrayHolder(#[allow(dead_code)] Option<tray_icon::TrayIcon>);
impl gpui::Global for TrayHolder {}

struct AppStateHolder(Entity<AppState>);
impl gpui::Global for AppStateHolder {}

fn main() {
    let (backend, ui_rx) = BackendHandle::spawn();
    let backend = Arc::new(backend);
    let backend_for_quit = Arc::clone(&backend);

    application()
        .with_assets(assets::AppAssets)
        .run(move |cx: &mut App| {
            let (tray_guard, show_id, quit_id) = match build_tray_icon() {
                Some((tray, s, q)) => (Some(tray), s, q),
                None => (None, String::new(), String::new()),
            };
            let quit_mode = if tray_guard.is_some() {
                QuitMode::Explicit
            } else {
                QuitMode::LastWindowClosed
            };
            cx.set_quit_mode(quit_mode);
            cx.set_global(TrayHolder(tray_guard));

            cx.on_app_quit(move |_cx| {
                let b = Arc::clone(&backend_for_quit);
                async move {
                    b.shutdown_and_logout();
                }
            })
            .detach();

            let backend_for_state = Arc::clone(&backend);
            let app_state =
                cx.new(|cx| AppState::new(backend_for_state, ui_rx, show_id, quit_id, cx));
            cx.set_global(AppStateHolder(app_state));

            let state = cx.global::<AppStateHolder>().0.clone();
            ui::open_or_focus_main_window(&state, cx);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icon_decodes_to_32x32_rgba() {
        let (rgba, w, h) = decode_tray_icon_rgba().expect("decode yeeng.ico");
        assert_eq!((w, h), (32, 32));
        assert_eq!(rgba.len(), 32 * 32 * 4);
    }
}
