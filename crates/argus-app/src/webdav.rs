//! WebDAV cloud backup configuration and shared helpers.
//!
//! The configuration file lives in the app config directory. The password is
//! protected with Windows DPAPI on disk; backup packages optionally include
//! it in plain text so another computer can restore the connection.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::settings::transfer::BackupCategory;

/// Default remote folder when the user leaves it empty.
pub const DEFAULT_REMOTE_DIR: &str = "Argus";

/// WebDAV backup settings, including the last backup result shown on the card.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WebDavConfig {
    pub url: String,
    pub username: String,
    #[serde(skip)]
    pub password: String,
    /// DPAPI-protected password (hex of the encrypted blob).
    pub password_protected: String,
    pub remote_dir: String,
    /// Optional device name / note; empty is its own retention group.
    pub device_name: String,
    /// Keep the newest N backups per device group; 0 means unlimited.
    pub keep_count: u32,
    /// Backup content categories.
    pub categories: Vec<BackupCategory>,
    pub last_backup_at: String,
    pub last_backup_ok: bool,
    pub last_backup_message: String,
}

impl Default for WebDavConfig {
    fn default() -> Self {
        Self {
            url: String::new(),
            username: String::new(),
            password: String::new(),
            password_protected: String::new(),
            remote_dir: DEFAULT_REMOTE_DIR.into(),
            device_name: String::new(),
            keep_count: 0,
            categories: BackupCategory::default_backup_categories(),
            last_backup_at: String::new(),
            last_backup_ok: false,
            last_backup_message: String::new(),
        }
    }
}

impl WebDavConfig {
    /// Loads the configuration; an unreadable file reads as unconfigured.
    pub fn load(path: &Path) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        let Ok(mut config) = serde_json::from_slice::<Self>(&bytes) else {
            return Self::default();
        };
        config.password = unprotect_password(&config.password_protected).unwrap_or_default();
        if config.remote_dir.trim().is_empty() {
            config.remote_dir = DEFAULT_REMOTE_DIR.into();
        }
        config
    }

    /// Writes the configuration atomically, protecting the password.
    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        self.password_protected = protect_password(&self.password).unwrap_or_default();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| std::io::Error::other(e.to_string()))?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&temp, bytes)?;
        let result = std::fs::rename(&temp, path);
        if result.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        result
    }

    /// The data included in a backup package when WebDAV settings are selected.
    /// The password is plain text here on purpose (warning shown in the UI).
    pub fn to_backup_value(&self) -> Value {
        json!({
            "url": self.url,
            "username": self.username,
            "password": self.password,
            "remoteDir": self.remote_dir,
            "deviceName": self.device_name,
            "keepCount": self.keep_count,
            "categories": self.categories,
        })
    }

    /// Applies a WebDAV settings section from a backup package.
    pub fn apply_backup_value(&mut self, value: &Value) {
        let Some(obj) = value.as_object() else {
            return;
        };
        let s = |key: &str| obj.get(key).and_then(Value::as_str).map(str::to_owned);
        if let Some(v) = s("url") {
            self.url = v;
        }
        if let Some(v) = s("username") {
            self.username = v;
        }
        if let Some(v) = s("password") {
            self.password = v;
        }
        if let Some(v) = s("remoteDir") {
            self.remote_dir = v;
        }
        if let Some(v) = s("deviceName") {
            self.device_name = v;
        }
        if let Some(v) = obj.get("keepCount").and_then(Value::as_u64) {
            self.keep_count = v.min(u32::MAX as u64) as u32;
        }
        if let Some(items) = obj.get("categories").and_then(Value::as_array) {
            self.categories = items
                .iter()
                .filter_map(|v| serde_json::from_value::<BackupCategory>(v.clone()).ok())
                .collect();
        }
    }

    /// Validates the fields needed for network operations.
    pub fn validate(&self, require_url: bool) -> Result<(), String> {
        let url = self.url.trim();
        if url.is_empty() {
            return if require_url {
                Err(argus_core::tr!("app.webdav.error.urlRequired"))
            } else {
                Ok(())
            };
        }
        let parsed =
            url::Url::parse(url).map_err(|_| argus_core::tr!("app.webdav.error.urlInvalid"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(argus_core::tr!("app.webdav.error.urlInvalid"));
        }
        Ok(())
    }

    /// The selected backup content, falling back to defaults when empty.
    pub fn selected_categories(&self) -> Vec<BackupCategory> {
        if self.categories.is_empty() {
            BackupCategory::default_backup_categories()
        } else {
            self.categories.clone()
        }
    }

    pub fn sanitized_device_name(&self) -> String {
        sanitize_device_name(&self.device_name)
    }
}

/// Removes path and reserved characters from a device name and limits its length.
pub fn sanitize_device_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .filter(|c| {
            !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control()
        })
        .map(|c| if c.is_whitespace() { '-' } else { c })
        .collect();
    let cleaned = cleaned.trim_matches(['-', '.']).trim_matches('-');
    cleaned.chars().take(24).collect()
}

/// Builds a manual backup file name (`Argus-backup-YYYY-MM-DD_HHmmss[-device].json`).
pub fn manual_file_name(now: time::OffsetDateTime, device: &str) -> String {
    let device = sanitize_device_name(device);
    let suffix = if device.is_empty() {
        String::new()
    } else {
        format!("-{device}")
    };
    format!(
        "Argus-backup-{:04}-{:02}-{:02}_{:02}{:02}{:02}{suffix}.json",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// Builds an automatic backup file name (`Argus-backup-YYYY-MM-DD[-device].json`).
pub fn auto_file_name(now: time::OffsetDateTime, device: &str) -> String {
    let device = sanitize_device_name(device);
    let suffix = if device.is_empty() {
        String::new()
    } else {
        format!("-{device}")
    };
    format!(
        "Argus-backup-{:04}-{:02}-{:02}{suffix}.json",
        now.year(),
        u8::from(now.month()),
        now.day()
    )
}

/// Information parsed from a remote backup file name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupName {
    pub name: String,
    pub device: String,
    pub manual: bool,
    /// Lexicographically sortable time key (`YYYY-MM-DD_HHmmss` or `YYYY-MM-DD`).
    pub sort_key: String,
}

pub fn parse_backup_file_name(name: &str) -> Option<BackupName> {
    if !name.starts_with("Argus-backup-") || !name.ends_with(".json") {
        return None;
    }
    let stem = &name["Argus-backup-".len()..name.len() - ".json".len()];
    let bytes = stem.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    let date = &stem[..10];
    if !date.bytes().enumerate().all(|(i, b)| {
        if i == 4 || i == 7 {
            b == b'-'
        } else {
            b.is_ascii_digit()
        }
    }) {
        return None;
    }
    let rest = &stem[10..];
    let (manual, rest) = if let Some(after) = rest.strip_prefix('_') {
        if after.len() < 6 || !after.as_bytes()[..6].iter().all(u8::is_ascii_digit) {
            return None;
        }
        (true, &after[6..])
    } else {
        (false, rest)
    };
    let device = rest.strip_prefix('-').unwrap_or("").to_owned();
    let sort_key = if manual {
        format!("{date}_{}", &stem[11..17])
    } else {
        format!("{date}_000000")
    };
    Some(BackupName {
        name: name.into(),
        device,
        manual,
        sort_key,
    })
}

/// Keeps the newest `keep` backups of `device` (empty is its own group) and
/// returns the older names to delete. `keep == 0` means unlimited.
pub fn expired_backups(names: &[String], device: &str, keep: u32) -> Vec<String> {
    if keep == 0 {
        return Vec::new();
    }
    let device = sanitize_device_name(device);
    let mut entries: Vec<BackupName> = names
        .iter()
        .filter_map(|name| parse_backup_file_name(name))
        .filter(|b| b.device == device)
        .collect();
    entries.sort_by(|a, b| {
        b.sort_key
            .cmp(&a.sort_key)
            .then_with(|| b.name.cmp(&a.name))
    });
    entries
        .into_iter()
        .skip(keep as usize)
        .map(|b| b.name)
        .collect()
}

/// Remote directory normalized without leading/trailing slashes.
pub fn normalize_remote_dir(dir: &str) -> String {
    let joined = dir
        .trim()
        .replace('\\', "/")
        .split('/')
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect::<Vec<_>>()
        .join("/");
    joined
}

/// Base URL trimmed to a trailing slash for joining paths.
pub fn base_url(url: &str) -> String {
    let url = url.trim();
    if url.ends_with('/') {
        url.to_owned()
    } else {
        format!("{url}/")
    }
}

/// Joins the remote directory and file name for WebDAV paths.
pub fn remote_path(dir: &str, name: &str) -> String {
    let dir = normalize_remote_dir(dir);
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

#[cfg(windows)]
fn protect_password(password: &str) -> std::io::Result<String> {
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };
    if password.is_empty() {
        return Ok(String::new());
    }
    let mut input = password.as_bytes().to_vec();
    let blob_in = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_mut_ptr(),
    };
    let mut blob_out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &blob_in,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut blob_out,
        )
    }
    .map_err(|e| std::io::Error::other(e.to_string()))?;
    let out =
        unsafe { std::slice::from_raw_parts(blob_out.pbData, blob_out.cbData as usize).to_vec() };
    unsafe {
        windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(
            blob_out.pbData.cast(),
        )))
    };
    Ok(hex_encode(&out))
}

#[cfg(windows)]
fn unprotect_password(protected: &str) -> std::io::Result<String> {
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };
    if protected.is_empty() {
        return Ok(String::new());
    }
    let mut bytes = hex_decode(protected)
        .ok_or_else(|| std::io::Error::other("protected password is not hex"))?;
    let mut blob_in = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_mut_ptr(),
    };
    let mut blob_out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &mut blob_in,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut blob_out,
        )
    }
    .map_err(|e| std::io::Error::other(e.to_string()))?;
    let out =
        unsafe { std::slice::from_raw_parts(blob_out.pbData, blob_out.cbData as usize).to_vec() };
    unsafe {
        windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(
            blob_out.pbData.cast(),
        )))
    };
    String::from_utf8(out).map_err(|e| std::io::Error::other(e.to_string()))
}

#[cfg(not(windows))]
fn protect_password(password: &str) -> std::io::Result<String> {
    Ok(hex_encode(password.as_bytes()))
}

#[cfg(not(windows))]
fn unprotect_password(protected: &str) -> std::io::Result<String> {
    let bytes = hex_decode(protected)
        .ok_or_else(|| std::io::Error::other("protected password is not hex"))?;
    String::from_utf8(bytes).map_err(|e| std::io::Error::other(e.to_string()))
}

fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    for pair in text.as_bytes().chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}
