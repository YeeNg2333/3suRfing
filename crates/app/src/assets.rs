//! Embedded static SVG assets served through GPUI's `AssetSource`.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

const HERO_ISOMETRIC: &[u8] = include_bytes!("../../../assets/ui/hero_isometric.svg");
const HERO_ISOMETRIC_ACTIVE: &[u8] = include_bytes!("../../../assets/ui/hero_isometric_active.svg");
const ICON_WIFI: &[u8] = include_bytes!("../../../assets/ui/icons/wifi.svg");
const ICON_USER: &[u8] = include_bytes!("../../../assets/ui/icons/user.svg");
const ICON_LOCK: &[u8] = include_bytes!("../../../assets/ui/icons/lock.svg");
const ICON_EYE: &[u8] = include_bytes!("../../../assets/ui/icons/eye.svg");
const ICON_EYE_OFF: &[u8] = include_bytes!("../../../assets/ui/icons/eye-off.svg");
const ICON_ARROW_RIGHT: &[u8] = include_bytes!("../../../assets/ui/icons/arrow-right.svg");
const ICON_HEADSET: &[u8] = include_bytes!("../../../assets/ui/icons/headset.svg");
const ICON_CHEVRON_RIGHT: &[u8] = include_bytes!("../../../assets/ui/icons/chevron-right.svg");
const ICON_HERO_WIFI_ARC_1: &[u8] = include_bytes!("../../../assets/ui/icons/hero-wifi-arc-1.svg");
const ICON_HERO_WIFI_ARC_2: &[u8] = include_bytes!("../../../assets/ui/icons/hero-wifi-arc-2.svg");
const ICON_HERO_WIFI_ARC_3: &[u8] = include_bytes!("../../../assets/ui/icons/hero-wifi-arc-3.svg");

const ALL_ASSETS: &[(&str, &[u8])] = &[
    ("hero_isometric.svg", HERO_ISOMETRIC),
    ("hero_isometric_active.svg", HERO_ISOMETRIC_ACTIVE),
    ("icons/wifi.svg", ICON_WIFI),
    ("icons/user.svg", ICON_USER),
    ("icons/lock.svg", ICON_LOCK),
    ("icons/eye.svg", ICON_EYE),
    ("icons/eye-off.svg", ICON_EYE_OFF),
    ("icons/arrow-right.svg", ICON_ARROW_RIGHT),
    ("icons/headset.svg", ICON_HEADSET),
    ("icons/chevron-right.svg", ICON_CHEVRON_RIGHT),
    ("icons/hero-wifi-arc-1.svg", ICON_HERO_WIFI_ARC_1),
    ("icons/hero-wifi-arc-2.svg", ICON_HERO_WIFI_ARC_2),
    ("icons/hero-wifi-arc-3.svg", ICON_HERO_WIFI_ARC_3),
];

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes = ALL_ASSETS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, data)| Cow::Borrowed(*data));
        Ok(bytes)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let items = ALL_ASSETS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect();
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_ui_svg_assets_load_valid_xml() {
        let source = AppAssets;
        for (name, _) in ALL_ASSETS {
            let loaded = source
                .load(name)
                .expect("load asset")
                .expect("asset exists");
            let text = std::str::from_utf8(&loaded).expect("utf-8 svg");
            assert!(
                text.contains("<svg") && text.contains("</svg>"),
                "{name} is not a complete SVG document"
            );
        }
        assert!(source.load("missing.svg").expect("load missing").is_none());
        assert_eq!(source.list("icons/").expect("list icons").len(), 11);
    }
}
