//! Portable export and import of Argus settings and interface preferences.
//!
//! Machine-bound, installation-bound and security-sensitive settings are
//! governed by one shared rule ([`keep_local`]): exporting resets them to
//! defaults before sparse serialization so they never enter the file, and
//! importing copies the local machine's current values back over whatever the
//! file contained. Preferences learned from what ran on this computer follow
//! the same rule ([`keep_local_preferences`]).

use std::io::{Read, Write};
use std::path::Path;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::Settings;
use super::store::saved_value;
use crate::preferences::{FilePreferenceStore, Preferences};

/// Current `argusConfig` format version written on export and accepted on import.
pub const FORMAT_VERSION: u64 = 2;

/// Maximum accepted configuration file size on import (4 MiB).
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Maximum accepted cloud backup size (64 MiB), including optional history files.
pub const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;

/// Backup content categories shared by local import/export and WebDAV backups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackupCategory {
    Settings,
    Rules,
    Preferences,
    WebDav,
    HistoryTraffic,
    HistoryData,
    Watch,
}

impl BackupCategory {
    pub const ALL: [Self; 7] = [
        Self::Settings,
        Self::Rules,
        Self::Preferences,
        Self::WebDav,
        Self::HistoryTraffic,
        Self::HistoryData,
        Self::Watch,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Rules => "rules",
            Self::Preferences => "preferences",
            Self::WebDav => "webDav",
            Self::HistoryTraffic => "historyTraffic",
            Self::HistoryData => "historyData",
            Self::Watch => "watch",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }

    /// Default backup content: settings, rules, preferences and traffic statistics.
    pub fn default_backup_categories() -> Vec<Self> {
        vec![
            Self::Settings,
            Self::Rules,
            Self::Preferences,
            Self::HistoryTraffic,
        ]
    }

    /// Categories included in a local configuration file export.
    pub fn local_export_categories() -> Vec<Self> {
        vec![Self::Settings, Self::Rules, Self::Preferences]
    }
}

/// One raw history-related file carried inside a backup package.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupFile {
    pub name: String,
    /// Base64-encoded file contents.
    pub data: String,
}

impl BackupFile {
    pub fn from_bytes(name: impl Into<String>, bytes: &[u8]) -> Self {
        Self {
            name: name.into(),
            data: base64::engine::general_purpose::STANDARD.encode(bytes),
        }
    }

    pub fn bytes(&self) -> Option<Vec<u8>> {
        base64::engine::general_purpose::STANDARD
            .decode(&self.data)
            .ok()
    }
}

/// Copies machine-local, installation-local and security-sensitive settings
/// from `local` onto `target`: the onboarding and seen version, the history
/// folder, hardware acceleration and the graphics adapter, kernel sensors
/// (enabling them installs a driver), AI access and the desktop monitor's
/// position on screen.
///
/// Export passes `&Settings::default()` as `local` so sparse serialization
/// omits every excluded field; import passes the running machine's current
/// `Settings` so local values survive untouched.
pub fn keep_local(target: &mut Settings, local: &Settings) {
    target.onboarding = local.onboarding;
    target.seen_version.clone_from(&local.seen_version);
    target.history_dir.clone_from(&local.history_dir);
    target.hardware_acceleration = local.hardware_acceleration;
    target.graphics_adapter = local.graphics_adapter.clone();
    target.kernel_sensors = local.kernel_sensors;
    target.sensor_setup_pending = local.sensor_setup_pending;
    target.ai_access = local.ai_access;
    target.desktop_monitor.position = local.desktop_monitor.position;
}

/// Combines imported settings with the local machine's preserved fields.
pub fn merge_settings(imported: &Settings, local: &Settings) -> Settings {
    let mut merged = imported.clone();
    keep_local(&mut merged, local);
    merged
}

/// Combines the selected categories of `imported` with the current local state.
pub fn merge_settings_selected(
    imported: &Settings,
    local: &Settings,
    categories: &[BackupCategory],
) -> Settings {
    let settings_selected = categories.contains(&BackupCategory::Settings);
    let rules_selected = categories.contains(&BackupCategory::Rules);
    let mut merged = if settings_selected {
        imported.clone()
    } else {
        local.clone()
    };
    if settings_selected && !rules_selected {
        merged.rules = local.rules.clone();
    }
    if rules_selected {
        merged.rules = imported.rules.clone();
    }
    keep_local(&mut merged, local);
    merged
}

/// Combines the preferences category of `imported` with the local preferences.
pub fn merge_preferences_selected(
    imported: &Preferences,
    local: &Preferences,
    categories: &[BackupCategory],
) -> Preferences {
    if categories.contains(&BackupCategory::Preferences) {
        merge_preferences(imported, local)
    } else {
        local.clone()
    }
}

/// The preference in which the history page keeps what the programs seen
/// running were: which sort as apps or as Windows' own, and the marks after
/// their names (32-bit, signature invalid, unsigned). It names the programs
/// that ran here, so it goes with the history and not with the
/// configuration.
pub const HISTORY_KINDS: &str = "history.kinds";

/// Preferences learned from what ran on this computer rather than chosen.
const LOCAL_PREFERENCES: [&str; 1] = [HISTORY_KINDS];

/// Copies the preferences learned on this computer from `local` onto
/// `target`, removing those `local` does not have. Export passes no
/// preferences as `local`, import the running ones.
pub fn keep_local_preferences(target: &mut Preferences, local: &Preferences) {
    for key in LOCAL_PREFERENCES {
        match local.get(key) {
            Some(value) => target.insert(key.to_owned(), value.clone()),
            None => target.remove(key),
        };
    }
}

/// Combines imported preferences with those learned on this computer.
pub fn merge_preferences(imported: &Preferences, local: &Preferences) -> Preferences {
    let mut merged = imported.clone();
    keep_local_preferences(&mut merged, local);
    merged
}

/// Which stage of configuration export or import encountered a [`TransferError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferOp {
    Export,
    ImportRead,
    ImportApply,
    Restart,
}

/// Structured failure returned when reading, validating or writing a
/// configuration file. Translated into localized UI text at the host boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferError {
    Io {
        kind: std::io::ErrorKind,
        code: Option<i32>,
    },
    TooLarge,
    NotArgusConfig,
    NewerVersion {
        version: u64,
    },
    Corrupt,
}

impl From<std::io::Error> for TransferError {
    fn from(error: std::io::Error) -> Self {
        Self::Io {
            kind: error.kind(),
            code: error.raw_os_error(),
        }
    }
}

impl TransferError {
    /// Reconstructs an [`std::io::Error`] carrying the OS code or kind for
    /// localized system message lookup.
    pub fn to_io_error(&self) -> Option<std::io::Error> {
        match self {
            Self::Io {
                code: Some(code), ..
            } => Some(std::io::Error::from_raw_os_error(*code)),
            Self::Io { kind, code: None } => Some((*kind).into()),
            _ => None,
        }
    }
}

/// Validated configuration parsed from an imported `.json` file.
#[derive(Debug, Clone)]
pub struct ImportedConfig {
    pub app_version: Option<String>,
    pub exported_at: Option<OffsetDateTime>,
    pub device_name: Option<String>,
    pub kind: Option<String>,
    pub categories: Vec<BackupCategory>,
    pub settings: Settings,
    pub preferences: Preferences,
    pub webdav: Option<Value>,
    pub traffic: Option<Value>,
    pub history_files: Vec<BackupFile>,
    pub watch_files: Vec<BackupFile>,
}

impl ImportedConfig {
    /// Categories actually present in the package.
    pub fn available_categories(&self) -> Vec<BackupCategory> {
        self.categories.clone()
    }

    /// Re-serializes the selected categories in the current format (fixtures/tests).
    pub fn export_selected(
        &self,
        settings: &Settings,
        preferences: &Preferences,
        app_version: &str,
        now: OffsetDateTime,
        categories: &[BackupCategory],
    ) -> serde_json::Result<Vec<u8>> {
        export_package(
            settings,
            preferences,
            ExportOptions {
                app_version,
                now,
                device_name: self.device_name.as_deref().unwrap_or(""),
                kind: self.kind.as_deref().unwrap_or("manual"),
                categories,
                webdav: self
                    .webdav
                    .clone()
                    .filter(|_| categories.contains(&BackupCategory::WebDav)),
                traffic: self
                    .traffic
                    .clone()
                    .filter(|_| categories.contains(&BackupCategory::HistoryTraffic)),
                history_files: categories
                    .contains(&BackupCategory::HistoryData)
                    .then(|| self.history_files.clone()),
                watch_files: categories
                    .contains(&BackupCategory::Watch)
                    .then(|| self.watch_files.clone()),
            },
        )
    }
}

/// Extra data included in a configuration / cloud backup package.
pub struct ExportOptions<'a> {
    pub app_version: &'a str,
    pub now: OffsetDateTime,
    pub device_name: &'a str,
    pub kind: &'a str,
    pub categories: &'a [BackupCategory],
    pub webdav: Option<Value>,
    pub traffic: Option<Value>,
    pub history_files: Option<Vec<BackupFile>>,
    pub watch_files: Option<Vec<BackupFile>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportedFile<'a> {
    argus_config: u64,
    app_version: &'a str,
    exported_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'a str>,
    categories: &'a [BackupCategory],
    settings: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    rules: Option<Vec<argus_core::rules::ProcessRule>>,
    preferences: Preferences,
    #[serde(skip_serializing_if = "Option::is_none")]
    webdav: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    traffic: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    history_files: Option<Vec<BackupFile>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    watch_files: Option<Vec<BackupFile>>,
}

/// Formats `now` as an ISO 8601 / RFC 3339 timestamp with its UTC offset to the
/// second, e.g. `2026-12-10T12:00:00+08:00`.
pub fn format_exported_at(now: OffsetDateTime) -> String {
    let offset = now.offset().whole_seconds();
    let sign = if offset < 0 { '-' } else { '+' };
    let abs = offset.unsigned_abs();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
        abs / 3600,
        (abs % 3600) / 60,
    )
}

/// Serializes in-memory `settings` and `preferences` into a pretty-printed
/// UTF-8 JSON configuration bundle, omitting default settings and local-only
/// fields and preferences.
pub fn export(
    settings: &Settings,
    preferences: &Preferences,
    app_version: &str,
    now: OffsetDateTime,
) -> serde_json::Result<Vec<u8>> {
    let categories = BackupCategory::local_export_categories();
    export_package(
        settings,
        preferences,
        ExportOptions {
            app_version,
            now,
            device_name: "",
            kind: "manual",
            categories: &categories,
            webdav: None,
            traffic: None,
            history_files: None,
            watch_files: None,
        },
    )
}

/// Serializes the chosen categories and optional history / WebDAV data into a
/// pretty-printed UTF-8 JSON backup package.
pub fn export_package(
    settings: &Settings,
    preferences: &Preferences,
    options: ExportOptions<'_>,
) -> serde_json::Result<Vec<u8>> {
    let categories = options.categories;
    let settings_selected = categories.contains(&BackupCategory::Settings);
    let rules_selected = categories.contains(&BackupCategory::Rules);
    let prefs_selected = categories.contains(&BackupCategory::Preferences);
    let mut clean = if settings_selected {
        settings.clone()
    } else {
        Settings::default()
    };
    if rules_selected && !settings_selected {
        clean.rules = settings.rules.clone();
    }
    if !rules_selected {
        clean.rules.clear();
    }
    keep_local(&mut clean, &Settings::default());
    let mut settings_value = saved_value(&clean)?;
    if let Some(object) = settings_value.as_object_mut() {
        // Rules are a category of their own in format 2.
        object.remove("rules");
    }
    let clean_prefs: Preferences = if prefs_selected {
        preferences
            .iter()
            .filter(|(key, _)| FilePreferenceStore::valid_key(key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    } else {
        Preferences::new()
    };
    let mut clean_prefs = clean_prefs;
    keep_local_preferences(&mut clean_prefs, &Preferences::new());
    let device_name =
        (!options.device_name.trim().is_empty()).then_some(options.device_name.trim());
    let payload = ExportedFile {
        argus_config: FORMAT_VERSION,
        app_version: options.app_version,
        exported_at: format_exported_at(options.now),
        device_name,
        kind: Some(options.kind),
        categories,
        settings: settings_value,
        rules: rules_selected.then(|| settings.rules.clone()),
        preferences: clean_prefs,
        webdav: options.webdav,
        traffic: options.traffic,
        history_files: options.history_files,
        watch_files: options.watch_files,
    };
    serde_json::to_vec_pretty(&payload)
}

/// Parses and validates raw bytes of a configuration file without modifying any
/// local state.
pub fn parse(bytes: &[u8]) -> Result<ImportedConfig, TransferError> {
    parse_with_limit(bytes, MAX_BYTES)
}

/// Parses a downloaded cloud backup package (up to [`MAX_PACKAGE_BYTES`]).
pub fn parse_package(bytes: &[u8]) -> Result<ImportedConfig, TransferError> {
    parse_with_limit(bytes, MAX_PACKAGE_BYTES)
}

fn parse_with_limit(bytes: &[u8], max: u64) -> Result<ImportedConfig, TransferError> {
    if bytes.len() as u64 > max {
        return Err(TransferError::TooLarge);
    }
    // Text that does not parse is damaged only if it names itself an Argus
    // configuration; anything else is some other file picked by mistake.
    let value: Value = serde_json::from_slice(bytes).map_err(|_| {
        if bytes.windows(13).any(|w| w == b"\"argusConfig\"") {
            TransferError::Corrupt
        } else {
            TransferError::NotArgusConfig
        }
    })?;
    let Value::Object(root) = value else {
        return Err(TransferError::NotArgusConfig);
    };
    let version = match root.get("argusConfig") {
        Some(Value::Number(number)) => match number.as_u64() {
            Some(0) | None => return Err(TransferError::NotArgusConfig),
            Some(v) => v,
        },
        _ => return Err(TransferError::NotArgusConfig),
    };
    if version > FORMAT_VERSION {
        return Err(TransferError::NewerVersion { version });
    }
    let app_version = match root.get("appVersion") {
        None | Some(Value::Null) => None,
        Some(Value::String(version)) => {
            let trimmed = version.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Some(_) => return Err(TransferError::Corrupt),
    };
    let exported_at = match root.get("exportedAt") {
        None | Some(Value::Null) => None,
        Some(Value::String(stamp)) => OffsetDateTime::parse(stamp.trim(), &Rfc3339).ok(),
        Some(_) => return Err(TransferError::Corrupt),
    };
    let device_name = match root.get("deviceName") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => {
            let trimmed = name.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Some(_) => return Err(TransferError::Corrupt),
    };
    let kind = match root.get("kind") {
        None | Some(Value::Null) => None,
        Some(Value::String(kind)) => Some(kind.clone()),
        Some(_) => return Err(TransferError::Corrupt),
    };
    let Some(settings_value @ Value::Object(_)) = root.get("settings") else {
        return Err(TransferError::Corrupt);
    };
    let mut settings: Settings =
        serde_json::from_value(settings_value.clone()).map_err(|_| TransferError::Corrupt)?;
    if version >= 2
        && let Some(rules) = root.get("rules")
        && !rules.is_null()
    {
        settings.rules =
            serde_json::from_value(rules.clone()).map_err(|_| TransferError::Corrupt)?;
    }
    settings.migrate();

    let Some(Value::Object(raw_prefs)) = root.get("preferences") else {
        return Err(TransferError::Corrupt);
    };
    let preferences: Preferences = raw_prefs
        .iter()
        .filter(|(key, _)| FilePreferenceStore::valid_key(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();

    let categories = match root.get("categories") {
        Some(Value::Array(items)) => {
            let mut categories = Vec::new();
            for item in items {
                let cat = item
                    .as_str()
                    .and_then(BackupCategory::parse)
                    .ok_or(TransferError::Corrupt)?;
                if !categories.contains(&cat) {
                    categories.push(cat);
                }
            }
            categories
        }
        Some(_) => return Err(TransferError::Corrupt),
        None => vec![BackupCategory::Settings, BackupCategory::Preferences],
    };

    let webdav = root.get("webdav").filter(|v| !v.is_null()).cloned();
    let traffic = root.get("traffic").filter(|v| !v.is_null()).cloned();
    let history_files = match root.get("historyFiles") {
        None | Some(Value::Null) => Vec::new(),
        Some(value) => serde_json::from_value(value.clone()).map_err(|_| TransferError::Corrupt)?,
    };
    let watch_files = match root.get("watchFiles") {
        None | Some(Value::Null) => Vec::new(),
        Some(value) => serde_json::from_value(value.clone()).map_err(|_| TransferError::Corrupt)?,
    };

    Ok(ImportedConfig {
        app_version,
        exported_at,
        device_name,
        kind,
        categories,
        settings,
        preferences,
        webdav,
        traffic,
        history_files,
        watch_files,
    })
}

/// Reads and validates a configuration file from disk, bounding memory usage to
/// [`MAX_BYTES`]. Logs only the failed stage and I/O error category, never the
/// file path or contents.
pub fn read_file(path: &Path) -> Result<ImportedConfig, TransferError> {
    let file = std::fs::File::open(path).map_err(|error| {
        argus_core::diagnostics::warn(
            "open config import file",
            argus_core::diagnostics::io(&error),
        );
        TransferError::from(error)
    })?;
    if file.metadata().is_ok_and(|meta| meta.len() > MAX_BYTES) {
        return Err(TransferError::TooLarge);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            argus_core::diagnostics::warn(
                "read config import file",
                argus_core::diagnostics::io(&error),
            );
            TransferError::from(error)
        })?;
    parse(&bytes)
}

/// Writes an exported configuration bundle atomically through a temporary file
/// in the destination directory before replacing `path`. Logs only the failed
/// stage and I/O error category, never the file path or contents.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), TransferError> {
    let mut stage = "create config export temporary file";
    let result = write_atomic(path, bytes, &mut stage);
    if let Err(error) = &result {
        argus_core::diagnostics::warn(stage, argus_core::diagnostics::io(error));
    }
    result.map_err(TransferError::from)
}

fn write_atomic(path: &Path, bytes: &[u8], stage: &mut &'static str) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let mut created = None;
    for attempt in 0..64u32 {
        let candidate = parent.join(format!(
            ".argus-config-{pid}-{}-{attempt}.tmp",
            nanos.wrapping_add(attempt)
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                created = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    let Some((temp, mut file)) = created else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "temporary file name exhausted",
        ));
    };
    let written = (|| -> std::io::Result<()> {
        *stage = "write temporary config export file";
        file.write_all(bytes)?;
        *stage = "flush temporary config export file";
        file.sync_all()
    })();
    drop(file);
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    *stage = "replace config export file";
    if let Err(error) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use argus_core::i18n::Locale;
    use argus_core::rules::ProcessRule;
    use serde_json::{Value, json};
    use time::{OffsetDateTime, UtcOffset};

    use super::*;
    use crate::settings::{
        DeskLayout, DeskStyle, GraphicsAdapter, Language, Metric, Reading, SelectedAdapter,
        TaskbarSize, Theme, TrayIcon, UpdateChannel,
    };

    fn sample_time() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_796_875_200)
            .unwrap()
            .to_offset(UtcOffset::from_hms(8, 0, 0).unwrap())
    }

    fn test_scratch(tag: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/argus-transfer-{tag}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn custom_local_settings() -> Settings {
        let mut settings = Settings {
            onboarding: 3,
            seen_version: "0.8.0".into(),
            history_dir: Some(PathBuf::from(r"D:\LocalOnly\History")),
            hardware_acceleration: false,
            graphics_adapter: GraphicsAdapter::Adapter(SelectedAdapter {
                vendor_id: 0x10DE,
                device_id: 0x28E0,
                sub_sys_id: Some(0x1234),
                pci: None,
                name: "Contoso GPU".into(),
            }),
            kernel_sensors: true,
            sensor_setup_pending: true,
            ai_access: true,
            ..Settings::default()
        };
        settings.desktop_monitor.position = Some([-1440, 64]);
        settings
    }

    #[test]
    fn export_omits_defaults_and_local_only_settings() {
        let mut settings = custom_local_settings();
        settings.theme = Theme::Dark;
        settings.close_to_tray = false;
        // `desktopMonitor` differs ONLY in `position` (which is local-only):
        // the entire `desktopMonitor` key must be absent, not `{}`.
        let prefs = BTreeMap::from([
            ("migrations".into(), json!(1)),
            ("netUnit".into(), json!("bits")),
        ]);
        let bytes = export(&settings, &prefs, "0.8.0", sample_time()).unwrap();
        let raw: Value = serde_json::from_slice(&bytes).unwrap();

        assert_eq!(raw["argusConfig"], 2);
        assert_eq!(raw["appVersion"], "0.8.0");
        assert_eq!(raw["exportedAt"], "2026-12-10T12:00:00+08:00");

        let exported_settings = raw["settings"].as_object().unwrap();
        assert_eq!(exported_settings.len(), 2);
        assert_eq!(exported_settings["theme"], "dark");
        assert_eq!(exported_settings["closeToTray"], false);
        for key in [
            "onboarding",
            "seenVersion",
            "historyDir",
            "hardwareAcceleration",
            "graphicsAdapter",
            "kernelSensors",
            "sensorSetupPending",
            "aiAccess",
            "desktopMonitor",
            "language",
            "trayVisible",
        ] {
            assert!(
                !exported_settings.contains_key(key),
                "unexpected key `{key}` in exported settings"
            );
        }

        // When other desktopMonitor options differ from default, they export
        // while `position` is still omitted.
        settings.desktop_monitor.enabled = true;
        settings.desktop_monitor.opacity = 80;
        let bytes = export(&settings, &prefs, "0.8.0", sample_time()).unwrap();
        let raw: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(raw["settings"]["desktopMonitor"]["enabled"], true);
        assert_eq!(raw["settings"]["desktopMonitor"]["opacity"], 80);
        assert!(raw["settings"]["desktopMonitor"].get("position").is_none());
    }

    #[test]
    fn import_merge_preserves_local_only_settings_and_resets_omitted_fields_to_default() {
        let mut local = custom_local_settings();
        // Local non-excluded settings that are omitted from the imported file
        // must revert to defaults rather than linger.
        local.close_to_tray = false;
        local.tray_icon = TrayIcon::Runner;
        local.update_channel = UpdateChannel::Beta;
        local.desktop_monitor.enabled = true;
        local.desktop_monitor.opacity = 70;

        // Crafted file includes every local-only field with conflicting values
        // to prove import ignores them, plus a subset of transferable settings.
        let file = json!({
            "argusConfig": 1,
            "appVersion": "0.7.9",
            "exportedAt": "2026-11-01T09:30:00+00:00",
            "settings": {
                "theme": "light",
                "onboarding": 99,
                "seenVersion": "9.9.9",
                "historyDir": r"C:\OtherMachine\History",
                "hardwareAcceleration": true,
                "graphicsAdapter": "auto",
                "kernelSensors": false,
                "aiAccess": false,
                "desktopMonitor": {
                    "layout": "strip",
                    "position": [500, 600]
                },
                "unknownFutureSetting": "ignored"
            },
            "preferences": {
                "navPosition": "top"
            }
        });
        let imported = parse(&serde_json::to_vec(&file).unwrap()).unwrap();
        assert_eq!(imported.app_version.as_deref(), Some("0.7.9"));
        assert!(imported.exported_at.is_some());

        let merged = merge_settings(&imported.settings, &local);
        // Transferable setting present in file:
        assert_eq!(merged.theme, Theme::Light);
        assert_eq!(merged.desktop_monitor.layout, DeskLayout::Strip);
        // Transferable settings omitted from file revert to defaults:
        assert!(merged.close_to_tray);
        assert_eq!(merged.tray_icon, TrayIcon::default());
        assert_eq!(merged.update_channel, UpdateChannel::default());
        assert!(!merged.desktop_monitor.enabled);
        assert_eq!(merged.desktop_monitor.opacity, 100);
        // Local-only settings keep the machine's current values:
        assert_eq!(merged.onboarding, local.onboarding);
        assert_eq!(merged.seen_version, local.seen_version);
        assert_eq!(merged.history_dir, local.history_dir);
        assert_eq!(merged.hardware_acceleration, local.hardware_acceleration);
        assert_eq!(merged.graphics_adapter, local.graphics_adapter);
        assert_eq!(merged.kernel_sensors, local.kernel_sensors);
        assert_eq!(merged.sensor_setup_pending, local.sensor_setup_pending);
        assert_eq!(merged.ai_access, local.ai_access);
        assert_eq!(
            merged.desktop_monitor.position,
            local.desktop_monitor.position
        );
    }

    #[test]
    fn programs_learned_from_history_stay_on_this_computer() {
        let learned = json!({
            "apps": ["contoso.exe"],
            "windows": [],
            "x86": ["legacy.exe"],
            "invalid": ["tampered.exe"],
            "unsigned": ["homebrew.exe"],
        });
        let prefs = BTreeMap::from([
            ("navPosition".into(), json!("top")),
            (HISTORY_KINDS.into(), learned.clone()),
        ]);
        let bytes = export(&Settings::default(), &prefs, "0.9.2", sample_time()).unwrap();
        let raw: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(raw["preferences"]["navPosition"], "top");
        assert!(raw["preferences"].get(HISTORY_KINDS).is_none());
        for name in ["contoso", "legacy", "tampered", "homebrew"] {
            assert!(!String::from_utf8_lossy(&bytes).contains(name), "{name}");
        }

        // A file that carries them anyway (another build, or edited) does
        // not replace what this computer learned, nor fills it in.
        let other = json!({"apps": ["fabrikam.exe"], "unsigned": ["fabrikam.exe"]});
        let file = json!({
            "argusConfig": 1,
            "settings": {},
            "preferences": { "navPosition": "left", HISTORY_KINDS: other },
        });
        let imported = parse(&serde_json::to_vec(&file).unwrap()).unwrap();
        let merged = merge_preferences(&imported.preferences, &prefs);
        assert_eq!(merged["navPosition"], "left");
        assert_eq!(merged[HISTORY_KINDS], learned);
        let merged = merge_preferences(&imported.preferences, &BTreeMap::new());
        assert!(!merged.contains_key(HISTORY_KINDS));
        assert_eq!(merged["navPosition"], "left");
    }

    #[test]
    fn rejects_missing_non_positive_integer_or_newer_format_version() {
        for not_config in [
            json!({}),
            json!({"settings": {}, "preferences": {}}),
            json!({"argusConfig": 0, "settings": {}, "preferences": {}}),
            json!({"argusConfig": -1, "settings": {}, "preferences": {}}),
            json!({"argusConfig": 1.5, "settings": {}, "preferences": {}}),
            json!({"argusConfig": "1", "settings": {}, "preferences": {}}),
            json!({"argusConfig": true, "settings": {}, "preferences": {}}),
            json!({"argusConfig": null, "settings": {}, "preferences": {}}),
            json!([1, 2, 3]),
        ] {
            let err = parse(&serde_json::to_vec(&not_config).unwrap()).unwrap_err();
            assert_eq!(err, TransferError::NotArgusConfig, "{not_config}");
        }

        for newer in [3u64, 4, 999, u64::MAX] {
            let payload = json!({
                "argusConfig": newer,
                "settings": {},
                "preferences": {},
            });
            assert_eq!(
                parse(&serde_json::to_vec(&payload).unwrap()).unwrap_err(),
                TransferError::NewerVersion { version: newer }
            );
        }
    }

    #[test]
    fn rejects_files_larger_than_4_mib() {
        let oversized = vec![b' '; (MAX_BYTES + 1) as usize];
        assert_eq!(parse(&oversized).unwrap_err(), TransferError::TooLarge);

        let dir = test_scratch("size");
        let path = dir.join("huge.json");
        std::fs::write(&path, &oversized).unwrap();
        assert_eq!(read_file(&path).unwrap_err(), TransferError::TooLarge);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejects_corrupt_json_and_non_object_sections() {
        // Not JSON at all: some other file, unless it names itself a configuration.
        for other in [
            b"".as_slice(),
            b"{broken".as_slice(),
            b"\x89PNG\r\n".as_slice(),
        ] {
            assert_eq!(parse(other).unwrap_err(), TransferError::NotArgusConfig);
        }
        for bad in [
            br#"{"argusConfig": 1, "settings": {"#.as_slice(),
            br#"{"argusConfig": 1}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": {}}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": {}, "preferences": null}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": {}, "preferences": []}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": {}, "preferences": "side"}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": {}, "preferences": 42}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": [], "preferences": {}}"#.as_slice(),
            br#"{"argusConfig": 1, "settings": null, "preferences": {}}"#.as_slice(),
            br#"{"argusConfig": 1, "appVersion": 123, "settings": {}, "preferences": {}}"#
                .as_slice(),
            br#"{"argusConfig": 1, "exportedAt": [], "settings": {}, "preferences": {}}"#
                .as_slice(),
        ] {
            assert_eq!(
                parse(bad).unwrap_err(),
                TransferError::Corrupt,
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn drops_invalid_preference_keys_and_keeps_valid_ones() {
        let too_long = "k".repeat(1025);
        let max_valid = "k".repeat(1024);
        let payload = json!({
            "argusConfig": 1,
            "settings": {},
            "preferences": {
                "": "empty",
                too_long: "oversized",
                max_valid.clone(): "kept",
                "migrations": 1,
                "processColumns": { "selected": ["name", "pid"] }
            }
        });
        let imported = parse(&serde_json::to_vec(&payload).unwrap()).unwrap();
        assert!(!imported.preferences.contains_key(""));
        assert_eq!(imported.preferences.len(), 3);
        assert_eq!(imported.preferences[&max_valid], "kept");
        assert_eq!(imported.preferences["migrations"], 1);
        assert_eq!(
            imported.preferences["processColumns"]["selected"],
            json!(["name", "pid"])
        );
    }

    #[test]
    fn round_trip_preserves_transferable_settings_and_preferences() {
        let mut source = custom_local_settings();
        source.language = Language::Locale(Locale::JaJp);
        source.theme = Theme::Dark;
        source.close_to_tray = false;
        source.tray_visible = false;
        source.tray_icon = TrayIcon::Share;
        source.minimized_interval = 10_000;
        source.tray_interval = 30_000;
        source.hotkey = "Ctrl+Shift+KeyM".into();
        source.hotkey_enabled = false;
        source.history = false;
        source.history_keep_days = Some(14);
        source.history_processes = 40;
        source.update_check = false;
        source.update_channel = UpdateChannel::Beta;
        source.whats_new = false;
        source.desktop_monitor.enabled = true;
        source.desktop_monitor.style = DeskStyle::Curves;
        source.desktop_monitor.metrics = vec![Reading::from(Metric::Cpu)];
        source.taskbar_monitor.enabled = true;
        source.taskbar_monitor.size = TaskbarSize::Large;
        source.taskbar_monitor.rows = 1;
        source.rules.push(ProcessRule {
            id: "rule-1".into(),
            name: "contoso.exe".into(),
            priority: Some(argus_core::actions::Priority::BelowNormal),
            efficiency: Some(true),
            enabled: true,
        });

        let preferences = BTreeMap::from([
            ("migrations".into(), json!(1)),
            ("navPosition".into(), json!("top")),
            ("fontSize".into(), json!(15)),
            ("uiScale".into(), json!(115)),
            (
                "tableSort.processes".into(),
                json!({"key": "cpu", "desc": true}),
            ),
        ]);

        let dir = test_scratch("rt");
        let path = dir.join("config.json");

        let bytes = export(&source, &preferences, "0.8.0", sample_time()).unwrap();
        write_file(&path, &bytes).unwrap();
        let imported = read_file(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(imported.app_version.as_deref(), Some("0.8.0"));
        assert_eq!(imported.exported_at, Some(sample_time()));
        assert_eq!(imported.preferences, preferences);

        let destination_local = Settings {
            onboarding: 1,
            seen_version: "0.8.1".into(),
            history_dir: Some(PathBuf::from(r"E:\DestMachine\History")),
            hardware_acceleration: true,
            graphics_adapter: GraphicsAdapter::Auto,
            kernel_sensors: false,
            ai_access: false,
            ..Settings::default()
        };
        let merged = merge_settings(&imported.settings, &destination_local);

        // Re-exporting from the destination produces identical transferable JSON.
        let reexported = export(&merged, &imported.preferences, "0.8.0", sample_time()).unwrap();
        assert_eq!(reexported, bytes);
    }
}
