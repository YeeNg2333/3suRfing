//! Platform boundary for hardware-bound secret encryption and login autostart.

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

use std::io::Write;
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

const KEY_SALT: &str = "3suRfing2026";
const NONCE_LEN: usize = 12;
const MAX_LOG_FILE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("hardware machine ID is unavailable")]
    MachineIdUnavailable,
    #[error("failed to encrypt secret")]
    EncryptFailed,
    #[error("failed to decrypt secret (wrong key or tampered ciphertext)")]
    DecryptFailed,
    #[error("platform I/O error: {0}")]
    Io(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AppConfig {
    pub username: String,
    pub password_enc: Option<String>,
    pub auth_mode: String,
    pub esurfing_url: String,
    pub wlanacip: String,
    pub wlanuserip: String,
    pub save_password: bool,
    pub auto_connect: bool,
    pub enable_watchdog: bool,
    pub autostart: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            username: String::new(),
            password_enc: None,
            auth_mode: "auto".to_string(),
            esurfing_url: String::new(),
            wlanacip: String::new(),
            wlanuserip: String::new(),
            save_password: true,
            auto_connect: false,
            enable_watchdog: true,
            autostart: false,
        }
    }
}

impl AppConfig {
    pub fn load(path: &Path) -> Result<Self, PlatformError> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|e| PlatformError::Io(format!("config parse error: {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(PlatformError::Io(e.to_string())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), PlatformError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| PlatformError::Io(e.to_string()))?;
        }
        let json =
            serde_json::to_string_pretty(self).map_err(|e| PlatformError::Io(e.to_string()))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| PlatformError::Io(e.to_string()))?;
        std::fs::rename(&tmp, path).map_err(|e| PlatformError::Io(e.to_string()))?;
        Ok(())
    }
}

pub fn derive_key(hardware_uuid: &str) -> [u8; 32] {
    let normalized = hardware_uuid.replace('-', "");
    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    hasher.update(KEY_SALT.as_bytes());
    hasher.finalize().into()
}

pub fn encrypt_secret(plaintext: &str, key: &[u8; 32]) -> Result<String, PlatformError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| PlatformError::EncryptFailed)?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|_| PlatformError::EncryptFailed)?;

    let mut combined = Vec::with_capacity(NONCE_LEN + ct.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ct);
    Ok(STANDARD.encode(combined))
}

pub fn decrypt_secret(token: &str, key: &[u8; 32]) -> Result<String, PlatformError> {
    let raw = STANDARD
        .decode(token.trim())
        .map_err(|_| PlatformError::DecryptFailed)?;
    if raw.len() <= NONCE_LEN {
        return Err(PlatformError::DecryptFailed);
    }
    let (nonce_bytes, ct) = raw.split_at(NONCE_LEN);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| PlatformError::DecryptFailed)?;
    let nonce = Nonce::from_slice(nonce_bytes);
    let pt = cipher
        .decrypt(nonce, ct)
        .map_err(|_| PlatformError::DecryptFailed)?;
    String::from_utf8(pt).map_err(|_| PlatformError::DecryptFailed)
}

#[cfg(target_os = "linux")]
pub use linux::AUTOSTART_LABEL;
#[cfg(target_os = "macos")]
pub use macos::AUTOSTART_LABEL;
#[cfg(target_os = "windows")]
pub use windows::AUTOSTART_LABEL;

#[cfg(target_os = "macos")]
pub fn read_hardware_uuid() -> Result<String, PlatformError> {
    macos::read_hardware_uuid()
}

#[cfg(target_os = "windows")]
pub fn read_hardware_uuid() -> Result<String, PlatformError> {
    windows::read_hardware_uuid()
}

#[cfg(target_os = "linux")]
pub fn read_hardware_uuid() -> Result<String, PlatformError> {
    linux::read_hardware_uuid()
}

#[cfg(target_os = "macos")]
pub fn default_config_path() -> PathBuf {
    macos::default_config_path()
}

#[cfg(target_os = "windows")]
pub fn default_config_path() -> PathBuf {
    windows::default_config_path()
}

#[cfg(target_os = "linux")]
pub fn default_config_path() -> PathBuf {
    linux::default_config_path()
}

pub fn default_log_path() -> PathBuf {
    default_config_path().with_file_name("3surfing.log")
}

pub fn append_log_line(path: &Path, timestamp: &str, message: &str) {
    append_log_line_with_limit(path, timestamp, message, MAX_LOG_FILE_BYTES);
}

fn append_log_line_with_limit(path: &Path, timestamp: &str, message: &str, max_bytes: u64) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() >= max_bytes) {
        let rotated = path.with_file_name("3surfing.log.old");
        let _ = std::fs::remove_file(&rotated);
        let _ = std::fs::rename(path, &rotated);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "[{timestamp}] {message}");
    }
}

#[cfg(target_os = "macos")]
pub fn set_autostart(enabled: bool, executable_path: &Path) -> Result<(), PlatformError> {
    let path = macos::default_launch_agent_path();
    if enabled {
        macos::enable_autostart_at(&path, executable_path)
    } else {
        macos::disable_autostart_at(&path)
    }
}

#[cfg(target_os = "windows")]
pub fn set_autostart(enabled: bool, executable_path: &Path) -> Result<(), PlatformError> {
    windows::set_autostart(enabled, executable_path)
}

#[cfg(target_os = "linux")]
pub fn set_autostart(enabled: bool, executable_path: &Path) -> Result<(), PlatformError> {
    linux::set_autostart(enabled, executable_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_gcm_round_trip_and_tamper_rejected() {
        let key = derive_key("12345678-1234-1234-1234-1234567890AB");
        let wrong_key = derive_key("FFFFFFFF-1234-1234-1234-1234567890AB");

        let token = encrypt_secret("p@ssword&中文!", &key).expect("encrypt");
        assert_eq!(
            decrypt_secret(&token, &key).expect("decrypt"),
            "p@ssword&中文!"
        );
        assert!(matches!(
            decrypt_secret(&token, &wrong_key),
            Err(PlatformError::DecryptFailed)
        ));

        // Flip a ciphertext byte
        let mut raw = STANDARD.decode(&token).unwrap();
        let mid = NONCE_LEN + 1;
        raw[mid] ^= 0x01;
        let tampered_ct = STANDARD.encode(&raw);
        assert!(matches!(
            decrypt_secret(&tampered_ct, &key),
            Err(PlatformError::DecryptFailed)
        ));

        // Flip a tag byte (last byte)
        let mut raw_tag = STANDARD.decode(&token).unwrap();
        if let Some(last) = raw_tag.last_mut() {
            *last ^= 0x80;
        }
        let tampered_tag = STANDARD.encode(&raw_tag);
        assert!(matches!(
            decrypt_secret(&tampered_tag, &key),
            Err(PlatformError::DecryptFailed)
        ));

        // Truncated token
        assert!(matches!(
            decrypt_secret(&STANDARD.encode([0u8; 4]), &key),
            Err(PlatformError::DecryptFailed)
        ));
    }

    #[test]
    fn empty_config_init_and_round_trip() {
        let dir = std::env::temp_dir().join(format!("3surfing_cfg_{}", std::process::id()));
        let path = dir.join("config.json");
        let _ = std::fs::remove_dir_all(&dir);

        let default_cfg = AppConfig::load(&path).expect("missing file -> default");
        assert_eq!(default_cfg, AppConfig::default());

        let mut cfg = default_cfg;
        cfg.username = "20240001".to_string();
        cfg.auth_mode = "student".to_string();
        cfg.save(&path).expect("save config");

        let loaded = AppConfig::load(&path).expect("reload config");
        assert_eq!(loaded, cfg);

        cfg.auth_mode = "teacher".to_string();
        cfg.save(&path).expect("overwrite config");
        let reloaded = AppConfig::load(&path).expect("reload overwritten config");
        assert_eq!(reloaded, cfg);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn hardware_uuid_reads_non_empty_on_windows() {
        let uuid = read_hardware_uuid().expect("MachineGuid");
        assert!(!uuid.is_empty());
        assert!(uuid.len() >= 16);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn registry_run_autostart_idempotent_in_temp_key() {
        use windows_registry::CURRENT_USER;

        let subkey = format!(r"Software\3suRfingTest_{}", std::process::id());
        let value_name = "3suRfing";
        let exe = Path::new(r"C:\Apps\3suRfing.exe");
        let _ = CURRENT_USER.remove_tree(&subkey);

        windows::enable_autostart_in(CURRENT_USER, &subkey, value_name, exe).expect("enable 1");
        windows::enable_autostart_in(CURRENT_USER, &subkey, value_name, exe).expect("enable 2");
        let key = CURRENT_USER.open(&subkey).expect("open temp key");
        let val = key.get_string(value_name).expect("get string");
        assert_eq!(val, r#""C:\Apps\3suRfing.exe""#);
        drop(key);

        windows::disable_autostart_in(CURRENT_USER, &subkey, value_name).expect("disable 1");
        windows::disable_autostart_in(CURRENT_USER, &subkey, value_name).expect("disable 2");

        let _ = CURRENT_USER.remove_tree(&subkey);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn hardware_uuid_reads_non_empty_on_macos() {
        let uuid = read_hardware_uuid().expect("IOPlatformUUID");
        assert!(!uuid.is_empty());
        assert!(uuid.len() >= 16);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn launch_agent_plist_idempotent_in_temp_dir() {
        let dir = std::env::temp_dir().join(format!("3surfing_plist_{}", std::process::id()));
        let plist = dir.join("com.yeeng.3surfing.plist");
        let exe = Path::new("/Applications/3suRfing.app/Contents/MacOS/3suRfing");

        macos::enable_autostart_at(&plist, exe).expect("enable 1");
        macos::enable_autostart_at(&plist, exe).expect("enable 2");
        let text = std::fs::read_to_string(&plist).expect("read plist");
        assert!(text.contains("com.yeeng.3surfing"));
        assert!(text.contains("/Applications/3suRfing.app/Contents/MacOS/3suRfing"));

        macos::disable_autostart_at(&plist).expect("disable 1");
        macos::disable_autostart_at(&plist).expect("disable 2");
        assert!(!plist.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hardware_uuid_reads_non_empty_on_linux() {
        let uuid = read_hardware_uuid().expect("machine-id");
        assert!(!uuid.is_empty());
        assert!(uuid.len() >= 16);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn xdg_autostart_desktop_idempotent_in_temp_dir() {
        let dir = std::env::temp_dir().join(format!("3surfing_desktop_{}", std::process::id()));
        let desktop = dir.join("3suRfing.desktop");
        let exe = Path::new("/usr/bin/3suRfing");

        linux::enable_autostart_at(&desktop, exe).expect("enable 1");
        linux::enable_autostart_at(&desktop, exe).expect("enable 2");
        let text = std::fs::read_to_string(&desktop).expect("read desktop");
        assert!(text.contains("[Desktop Entry]"));
        assert!(text.contains("Exec=/usr/bin/3suRfing"));
        assert!(text.contains("X-GNOME-Autostart-enabled=true"));

        linux::disable_autostart_at(&desktop).expect("disable 1");
        linux::disable_autostart_at(&desktop).expect("disable 2");
        assert!(!desktop.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn machine_id_fallback_reads_second_path() {
        let dir = std::env::temp_dir().join(format!("3surfing_mid_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let missing = dir.join("missing-machine-id");
        let fallback = dir.join("dbus-machine-id");
        std::fs::write(&fallback, "0123456789abcdef0123456789abcdef\n").expect("write fallback");

        let got = linux::read_machine_id_from(&[&missing, &fallback]).expect("read fallback");
        assert_eq!(got, "0123456789abcdef0123456789abcdef");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn autostart_prefers_appimage_env_when_present() {
        let fallback = Path::new("/tmp/.mount_3suRfing/usr/bin/3suRfing");
        let appimage = std::ffi::OsStr::new("/home/user/Applications/3suRfing.AppImage");
        let empty = std::ffi::OsStr::new("");

        assert_eq!(
            linux::resolve_autostart_executable_from(fallback, Some(appimage)),
            PathBuf::from(appimage)
        );
        assert_eq!(
            linux::resolve_autostart_executable_from(fallback, Some(empty)),
            fallback.to_path_buf()
        );
        assert_eq!(
            linux::resolve_autostart_executable_from(fallback, None),
            fallback.to_path_buf()
        );
    }

    #[test]
    fn log_append_and_rotation_works_in_temp_dir() {
        let dir = std::env::temp_dir().join(format!("3surfing_log_{}", std::process::id()));
        let log_path = dir.join("3surfing.log");
        let old_path = dir.join("3surfing.log.old");
        let _ = std::fs::remove_dir_all(&dir);

        append_log_line_with_limit(&log_path, "2026-12-28 21:00:00", "first line", 64);
        append_log_line_with_limit(&log_path, "2026-12-28 21:00:01", "second line here", 64);
        let content = std::fs::read_to_string(&log_path).expect("read log");
        assert!(content.contains("[2026-12-28 21:00:00] first line"));
        assert!(content.contains("[2026-12-28 21:00:01] second line here"));
        assert!(!old_path.exists());

        // Trigger rotation once current file length >= 64 bytes.
        append_log_line_with_limit(&log_path, "2026-12-28 21:00:02", "after rotation", 64);
        assert!(old_path.exists());
        let old_content = std::fs::read_to_string(&old_path).expect("read rotated log");
        assert!(old_content.contains("first line"));
        let new_content = std::fs::read_to_string(&log_path).expect("read new log");
        assert!(new_content.contains("after rotation"));
        assert!(!new_content.contains("first line"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
