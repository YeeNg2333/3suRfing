//! macOS platform integration: `IOPlatformUUID` via IOKit FFI and `LaunchAgents` plist.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};

use super::PlatformError;

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFMutableDictionaryRef = *mut c_void;
type IOObjectT = u32;
type IORegistryEntryT = IOObjectT;
type MachPortT = u32;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_IO_MAIN_PORT_DEFAULT: MachPortT = 0;

pub const AUTOSTART_LABEL: &str = "LaunchAgents";

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    fn IOServiceGetMatchingService(
        main_port: MachPortT,
        matching: CFMutableDictionaryRef,
    ) -> IOObjectT;
    fn IORegistryEntryCreateCFProperty(
        entry: IORegistryEntryT,
        key: CFStringRef,
        allocator: CFAllocatorRef,
        options: u32,
    ) -> CFTypeRef;
    fn IOObjectRelease(object: IOObjectT) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(
        alloc: CFAllocatorRef,
        c_str: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;
    fn CFRelease(cf: CFTypeRef);
}

/// Read `IOPlatformUUID` directly through IOKit and CoreFoundation (no `ioreg` subprocess).
pub fn read_hardware_uuid() -> Result<String, PlatformError> {
    let class_name =
        CString::new("IOPlatformExpertDevice").map_err(|_| PlatformError::MachineIdUnavailable)?;
    let key_name =
        CString::new("IOPlatformUUID").map_err(|_| PlatformError::MachineIdUnavailable)?;

    unsafe {
        let matching = IOServiceMatching(class_name.as_ptr());
        if matching.is_null() {
            return Err(PlatformError::MachineIdUnavailable);
        }
        // IOServiceGetMatchingService consumes `matching`.
        let service = IOServiceGetMatchingService(K_IO_MAIN_PORT_DEFAULT, matching);
        if service == 0 {
            return Err(PlatformError::MachineIdUnavailable);
        }

        let cf_key = CFStringCreateWithCString(
            std::ptr::null(),
            key_name.as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        if cf_key.is_null() {
            IOObjectRelease(service);
            return Err(PlatformError::MachineIdUnavailable);
        }

        let cf_value = IORegistryEntryCreateCFProperty(service, cf_key, std::ptr::null(), 0);
        CFRelease(cf_key);
        IOObjectRelease(service);

        if cf_value.is_null() {
            return Err(PlatformError::MachineIdUnavailable);
        }

        let mut buf = [0u8; 128];
        let ok = CFStringGetCString(
            cf_value,
            buf.as_mut_ptr().cast::<c_char>(),
            buf.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
        );
        CFRelease(cf_value);

        if ok == 0 {
            return Err(PlatformError::MachineIdUnavailable);
        }

        let s = CStr::from_ptr(buf.as_ptr().cast::<c_char>())
            .to_str()
            .map_err(|_| PlatformError::MachineIdUnavailable)?
            .trim()
            .to_string();
        if s.is_empty() {
            Err(PlatformError::MachineIdUnavailable)
        } else {
            Ok(s)
        }
    }
}

pub fn default_config_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("3suRfing")
        .join("config.json")
}

pub fn default_launch_agent_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Library")
        .join("LaunchAgents")
        .join("com.yeeng.3surfing.plist")
}

fn escape_xml_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn render_launch_agent_plist(executable_path: &Path) -> String {
    let exe = escape_xml_attr(&executable_path.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>com.yeeng.3surfing</string>
	<key>ProgramArguments</key>
	<array>
		<string>{exe}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<false/>
</dict>
</plist>
"#
    )
}

pub fn enable_autostart_at(plist_path: &Path, executable_path: &Path) -> Result<(), PlatformError> {
    if let Some(parent) = plist_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| PlatformError::Io(e.to_string()))?;
    }
    let content = render_launch_agent_plist(executable_path);
    let tmp = plist_path.with_extension("plist.tmp");
    std::fs::write(&tmp, content).map_err(|e| PlatformError::Io(e.to_string()))?;
    std::fs::rename(&tmp, plist_path).map_err(|e| PlatformError::Io(e.to_string()))?;
    Ok(())
}

pub fn disable_autostart_at(plist_path: &Path) -> Result<(), PlatformError> {
    match std::fs::remove_file(plist_path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(PlatformError::Io(e.to_string())),
    }
}
