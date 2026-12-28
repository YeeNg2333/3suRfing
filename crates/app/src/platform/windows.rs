//! Windows platform integration: `MachineGuid` and `HKCU\...\Run` registry autostart.

use std::path::{Path, PathBuf};

use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

use super::PlatformError;

const CRYPTOGRAPHY_KEY: &str = r"SOFTWARE\Microsoft\Cryptography";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "3suRfing";
const KEY_WOW64_64KEY: u32 = 0x0100;
const HRESULT_FILE_NOT_FOUND: u32 = 0x8007_0002;

pub const AUTOSTART_LABEL: &str = "注册表 Run";

/// Read `MachineGuid` directly from the 64-bit registry view (no subprocesses).
pub fn read_hardware_uuid() -> Result<String, PlatformError> {
    let key = LOCAL_MACHINE
        .options()
        .read()
        .access(KEY_WOW64_64KEY)
        .open(CRYPTOGRAPHY_KEY)
        .or_else(|_| LOCAL_MACHINE.options().read().open(CRYPTOGRAPHY_KEY))
        .map_err(|_| PlatformError::MachineIdUnavailable)?;

    let guid = key
        .get_string("MachineGuid")
        .map_err(|_| PlatformError::MachineIdUnavailable)?;
    let trimmed = guid.trim().to_string();
    if trimmed.is_empty() {
        Err(PlatformError::MachineIdUnavailable)
    } else {
        Ok(trimmed)
    }
}

pub fn default_config_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("3suRfing")
        .join("config.json")
}

pub fn format_autostart_command(executable_path: &Path) -> String {
    format!("\"{}\"", executable_path.to_string_lossy())
}

pub fn enable_autostart_in(
    root: &Key,
    subkey: &str,
    value_name: &str,
    executable_path: &Path,
) -> Result<(), PlatformError> {
    let key = root
        .create(subkey)
        .map_err(|e| PlatformError::Io(e.to_string()))?;
    key.set_string(value_name, format_autostart_command(executable_path))
        .map_err(|e| PlatformError::Io(e.to_string()))?;
    Ok(())
}

pub fn disable_autostart_in(
    root: &Key,
    subkey: &str,
    value_name: &str,
) -> Result<(), PlatformError> {
    let key = match root.options().write().open(subkey) {
        Ok(k) => k,
        Err(err) if err.code().0 as u32 == HRESULT_FILE_NOT_FOUND => return Ok(()),
        Err(err) => return Err(PlatformError::Io(err.to_string())),
    };
    match key.remove_value(value_name) {
        Ok(()) => Ok(()),
        Err(err) if err.code().0 as u32 == HRESULT_FILE_NOT_FOUND => Ok(()),
        Err(err) => Err(PlatformError::Io(err.to_string())),
    }
}

pub fn set_autostart(enabled: bool, executable_path: &Path) -> Result<(), PlatformError> {
    if enabled {
        enable_autostart_in(CURRENT_USER, RUN_KEY, RUN_VALUE_NAME, executable_path)
    } else {
        disable_autostart_in(CURRENT_USER, RUN_KEY, RUN_VALUE_NAME)
    }
}
