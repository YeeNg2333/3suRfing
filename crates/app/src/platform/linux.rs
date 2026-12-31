//! Linux platform integration: `/etc/machine-id` hardware ID, XDG config, and XDG autostart.

use std::path::{Path, PathBuf};

use super::PlatformError;

pub const AUTOSTART_LABEL: &str = "XDG Autostart";

const MACHINE_ID_PATHS: &[&str] = &["/etc/machine-id", "/var/lib/dbus/machine-id"];

pub fn read_machine_id_from(paths: &[&Path]) -> Result<String, PlatformError> {
    for path in paths {
        if let Ok(text) = std::fs::read_to_string(path) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
    }
    Err(PlatformError::MachineIdUnavailable)
}

pub fn read_hardware_uuid() -> Result<String, PlatformError> {
    let paths: Vec<&Path> = MACHINE_ID_PATHS.iter().map(Path::new).collect();
    read_machine_id_from(&paths)
}

pub fn default_config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("3suRfing")
        .join("config.json")
}

pub fn default_autostart_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("autostart")
        .join("3suRfing.desktop")
}

fn escape_desktop_exec(executable_path: &Path) -> String {
    let raw = executable_path.to_string_lossy();
    let needs_quote = raw.chars().any(|ch| {
        ch.is_whitespace()
            || matches!(
                ch,
                '"' | '\''
                    | '\\'
                    | '>'
                    | '<'
                    | '~'
                    | '|'
                    | '&'
                    | ';'
                    | '$'
                    | '*'
                    | '?'
                    | '#'
                    | '('
                    | ')'
                    | '`'
            )
    });
    if !needs_quote {
        return raw.into_owned();
    }
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        if matches!(ch, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

pub fn render_autostart_desktop(executable_path: &Path) -> String {
    let exec = escape_desktop_exec(executable_path);
    format!(
        "[Desktop Entry]\n\
Type=Application\n\
Version=1.0\n\
Name=3suRfing\n\
Comment=China Telecom Campus Network Client\n\
Exec={exec}\n\
Icon=3suRfing\n\
Terminal=false\n\
Categories=Network;Utility;\n\
X-GNOME-Autostart-enabled=true\n"
    )
}

pub fn enable_autostart_at(
    desktop_path: &Path,
    executable_path: &Path,
) -> Result<(), PlatformError> {
    if let Some(parent) = desktop_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| PlatformError::Io(e.to_string()))?;
    }
    let content = render_autostart_desktop(executable_path);
    let tmp = desktop_path.with_extension("desktop.tmp");
    std::fs::write(&tmp, content).map_err(|e| PlatformError::Io(e.to_string()))?;
    std::fs::rename(&tmp, desktop_path).map_err(|e| PlatformError::Io(e.to_string()))?;
    Ok(())
}

pub fn disable_autostart_at(desktop_path: &Path) -> Result<(), PlatformError> {
    match std::fs::remove_file(desktop_path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(PlatformError::Io(e.to_string())),
    }
}

pub fn resolve_autostart_executable_from(
    executable_path: &Path,
    appimage_env: Option<&std::ffi::OsStr>,
) -> PathBuf {
    match appimage_env {
        Some(val) if !val.is_empty() => PathBuf::from(val),
        _ => executable_path.to_path_buf(),
    }
}

pub fn set_autostart(enabled: bool, executable_path: &Path) -> Result<(), PlatformError> {
    let path = default_autostart_path();
    if enabled {
        let appimage = std::env::var_os("APPIMAGE");
        let effective = resolve_autostart_executable_from(executable_path, appimage.as_deref());
        enable_autostart_at(&path, &effective)
    } else {
        disable_autostart_at(&path)
    }
}
