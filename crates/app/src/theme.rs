//! Color, layout, and typography constants matching the approved Figma frames (`46:2`, `46:179`, `46:355`).

pub const WINDOW_BORDER: u32 = 0x74766b;
pub const TITLEBAR_BG: u32 = 0xf6f5ed;
#[cfg(not(target_os = "macos"))]
pub const TITLEBAR_BTN_HOVER_BG: u32 = 0xe1e0d5;
#[cfg(not(target_os = "macos"))]
pub const TITLEBAR_CLOSE_HOVER_BG: u32 = 0xd9383a;
#[cfg(not(target_os = "macos"))]
pub const TITLEBAR_CLOSE_HOVER_FG: u32 = 0xf6f5ed;

pub const BRAND_BG: u32 = 0x1c1e1a;
pub const BRAND_DIVIDER: u32 = 0x505348;
pub const BRAND_TEXT_PRIMARY: u32 = 0xf5f4eb;
pub const BRAND_TEXT_MUTED: u32 = 0xa6a99c;

pub const PAPER_BG: u32 = 0xf1f0e7;
pub const SURFACE_BG: u32 = 0xf6f5ed;
pub const INPUT_BORDER: u32 = 0xaaa99c;
pub const CARD_BORDER: u32 = 0xbdbeb0;
pub const OUTLINE_BORDER: u32 = 0x888a7e;
pub const HELP_TILE_BG: u32 = 0xe1e0d5;

pub const INK_PRIMARY: u32 = 0x1b1d18;
pub const INK_SECONDARY: u32 = 0x515247;
pub const INK_MUTED: u32 = 0x777a6d;

pub const YELLOW_ACCENT: u32 = 0xf4ec41;
pub const YELLOW_DONE_BORDER: u32 = 0x939127;
pub const YELLOW_TEXT_MUTED: u32 = 0x3f401c;
pub const YELLOW_ELAPSED: u32 = 0xd7d150;

pub const STATUS_ERROR: u32 = 0xff7f79;

pub const WINDOW_WIDTH: f32 = 1000.0;
pub const WINDOW_HEIGHT: f32 = 650.0;
pub const TITLEBAR_HEIGHT: f32 = 43.0;
pub const BRAND_PANE_WIDTH: f32 = 454.0;
pub const CONTENT_COLUMN_WIDTH: f32 = 440.0;
pub const PANE_TOP_PADDING: f32 = 38.0;
pub const PANE_BOTTOM_PADDING: f32 = 30.0;
pub const PANE_HEADER_GAP: f32 = 22.0;
pub const CARD_INNER_PX: f32 = 14.0;

#[cfg(target_os = "macos")]
pub const MONO_FONT: &str = "Menlo";
#[cfg(target_os = "linux")]
pub const MONO_FONT: &str = "monospace";
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub const MONO_FONT: &str = "Consolas";
