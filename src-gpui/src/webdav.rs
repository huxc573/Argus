//! WebDAV cloud backup: configuration storage, a small WebDAV client and
//! background backup/restore helpers shared with the settings interface.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use argus_app::preferences::Preferences;
use argus_app::settings::Settings;
use argus_app::settings::transfer::{
    self, BackupCategory, BackupFile, ExportOptions, ImportedConfig, MAX_PACKAGE_BYTES,
};
use argus_app::webdav::{
    WebDavConfig, auto_file_name, base_url, expired_backups, manual_file_name,
    normalize_remote_dir, remote_path,
};
use serde::Serialize;
use serde_json::{Value, json};
use time::OffsetDateTime;

use crate::native_runtime::Host;

/// One remote backup listed through PROPFIND.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteBackup {
    pub name: String,
    pub device: String,
    pub manual: bool,
    pub size: Option<u64>,
    pub modified: Option<String>,
    pub sort_key: String,
}

impl RemoteBackup {
    pub fn kind_label(&self) -> String {
        if self.manual {
            argus_core::tr!("settings.webdav.kind.manual")
        } else {
            argus_core::tr!("settings.webdav.kind.auto")
        }
    }

    pub fn device_label(&self) -> String {
        if self.device.is_empty() {
            argus_core::tr!("settings.webdav.unnamedDevice")
        } else {
            self.device.clone()
        }
    }

    /// The backup's human-readable name: the timestamp from its file name,
    /// without repeating the device name in the file suffix.
    pub fn display_title(&self) -> String {
        let key = self.sort_key.as_str();
        let bytes = key.as_bytes();
        if bytes.len() >= 17 && bytes[10] == b'_' {
            if self.manual {
                format!(
                    "{} {}:{}:{}",
                    &key[..10],
                    &key[11..13],
                    &key[13..15],
                    &key[15..17]
                )
            } else {
                key[..10].to_owned()
            }
        } else {
            self.name.clone()
        }
    }
}

fn config_path(host: &Host) -> Option<PathBuf> {
    host.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join("webdav.json"))
}

pub fn load_config(host: &Host) -> WebDavConfig {
    config_path(host)
        .map(|path| WebDavConfig::load(&path))
        .unwrap_or_default()
}

pub fn save_config(host: &Host, config: &mut WebDavConfig) -> Result<(), String> {
    let path =
        config_path(host).ok_or_else(|| argus_core::tr!("settings.webdav.error.configDir"))?;
    config
        .save(&path)
        .map_err(|error| argus_core::tr!("settings.webdav.error.saveConfig", error = error))
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|error| argus_core::tr!("settings.webdav.error.client", error = error))
}

fn auth(request: reqwest::RequestBuilder, config: &WebDavConfig) -> reqwest::RequestBuilder {
    if config.username.trim().is_empty() && config.password.is_empty() {
        request
    } else {
        request.basic_auth(config.username.trim(), Some(&config.password))
    }
}

fn dav_url(config: &WebDavConfig, relative: &str) -> Result<url::Url, String> {
    let mut url = url::Url::parse(&base_url(&config.url))
        .map_err(|_| argus_core::tr!("settings.webdav.error.urlParse"))?;
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| argus_core::tr!("settings.webdav.error.urlPath"))?;
        for part in relative.split('/').filter(|p| !p.is_empty()) {
            segments.push(part);
        }
    }
    Ok(url)
}

fn status_error(status: reqwest::StatusCode) -> String {
    match status.as_u16() {
        401 | 403 => argus_core::tr!("settings.webdav.error.auth"),
        404 => argus_core::tr!("settings.webdav.error.notFound"),
        405 => argus_core::tr!("settings.webdav.error.method"),
        409 | 423 => argus_core::tr!("settings.webdav.error.locked"),
        507 => argus_core::tr!("settings.webdav.error.quota"),
        code => argus_core::tr!("settings.webdav.error.status", code = code),
    }
}

fn request_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        argus_core::tr!("settings.webdav.error.timeout")
    } else if error.is_connect() {
        argus_core::tr!("settings.webdav.error.connect")
    } else {
        argus_core::tr!("settings.webdav.error.request", error = error)
    }
}

fn propfind_body() -> &'static str {
    r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:"><d:prop><d:displayname/><d:getcontentlength/><d:getlastmodified/><d:resourcetype/></d:prop></d:propfind>"#
}

async fn ensure_directory(client: &reqwest::Client, config: &WebDavConfig) -> Result<(), String> {
    let dir = normalize_remote_dir(&config.remote_dir);
    if dir.is_empty() {
        return Ok(());
    }
    let mut prefix = String::new();
    for part in dir.split('/') {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        let url = dav_url(config, &prefix)?;
        let response = auth(
            client
                .request(
                    reqwest::Method::from_bytes(b"PROPFIND").unwrap(),
                    url.clone(),
                )
                .header("Depth", "0")
                .body(propfind_body()),
            config,
        )
        .send()
        .await
        .map_err(request_error)?;
        if response.status().is_success() {
            continue;
        }
        if response.status().as_u16() == 404 || response.status().as_u16() == 409 {
            let response = auth(
                client.request(reqwest::Method::from_bytes(b"MKCOL").unwrap(), url),
                config,
            )
            .send()
            .await
            .map_err(request_error)?;
            let status = response.status();
            if !status.is_success() && status.as_u16() != 405 {
                return Err(status_error(status));
            }
        } else {
            return Err(status_error(response.status()));
        }
    }
    Ok(())
}

pub fn test_connection(config: &WebDavConfig) -> Result<(), String> {
    config.validate(true)?;
    crate::async_runtime::block_on(async {
        let client = client()?;
        ensure_directory(&client, config).await?;
        let dir = normalize_remote_dir(&config.remote_dir);
        let url = dav_url(config, &dir)?;
        let response = auth(
            client
                .request(reqwest::Method::from_bytes(b"PROPFIND").unwrap(), url)
                .header("Depth", "0")
                .body(propfind_body()),
            config,
        )
        .send()
        .await
        .map_err(request_error)?;
        let status = response.status();
        if status.is_success() || status.as_u16() == 207 {
            Ok(())
        } else {
            Err(status_error(status))
        }
    })
}

pub fn backup_now(
    host: &Host,
    settings: &Settings,
    preferences: &Preferences,
    config: &mut WebDavConfig,
    automatic: bool,
) -> Result<(String, usize), String> {
    config.validate(true)?;
    let categories = config.selected_categories();
    if categories.is_empty() {
        return Err(argus_core::tr!("settings.webdav.error.selectContent"));
    }
    let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
    let device = config.sanitized_device_name();
    let bytes = build_package(
        host,
        settings,
        preferences,
        config,
        &categories,
        if automatic { "auto" } else { "manual" },
        now,
    )?;
    let file_name = if automatic {
        auto_file_name(now, &device)
    } else {
        manual_file_name(now, &device)
    };
    let result = crate::async_runtime::block_on(async {
        let client = client()?;
        ensure_directory(&client, config).await?;
        let dir = normalize_remote_dir(&config.remote_dir);
        let url = dav_url(config, &remote_path(&dir, &file_name))?;
        let response = auth(
            client
                .put(url)
                .header("Content-Type", "application/json")
                .body(bytes.clone()),
            config,
        )
        .send()
        .await
        .map_err(request_error)?;
        let status = response.status();
        if !status.is_success() {
            return Err(status_error(status));
        }
        if config.keep_count > 0 {
            if let Ok(entries) = list_remote_raw(&client, config).await {
                for name in expired_backups(&entries, &device, config.keep_count) {
                    if let Ok(url) = dav_url(config, &remote_path(&dir, &name)) {
                        let _ = auth(client.delete(url), config).send().await;
                    }
                }
            }
        }
        Ok::<(), String>(())
    });
    match result {
        Ok(()) => {
            let message = argus_core::tr!(
                "settings.webdav.backupSuccess",
                size = theme_size(bytes.len() as f64)
            );
            config.last_backup_at = format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                now.year(),
                u8::from(now.month()),
                now.day(),
                now.hour(),
                now.minute()
            );
            config.last_backup_ok = true;
            config.last_backup_message = message.clone();
            let _ = save_config(host, config);
            Ok((message, bytes.len()))
        }
        Err(error) => {
            let message = argus_core::tr!("settings.webdav.backupFailed", error = error);
            config.last_backup_at = format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                now.year(),
                u8::from(now.month()),
                now.day(),
                now.hour(),
                now.minute()
            );
            config.last_backup_ok = false;
            config.last_backup_message = message.clone();
            let _ = save_config(host, config);
            Err(message)
        }
    }
}

fn theme_size(bytes: f64) -> String {
    let kb = bytes / 1024.;
    if kb >= 1024. {
        format!("{:.2} MB", kb / 1024.)
    } else {
        format!("{kb:.1} KB")
    }
}

pub fn build_package(
    host: &Host,
    settings: &Settings,
    preferences: &Preferences,
    config: &WebDavConfig,
    categories: &[BackupCategory],
    kind: &str,
    now: OffsetDateTime,
) -> Result<Vec<u8>, String> {
    let webdav = categories
        .contains(&BackupCategory::WebDav)
        .then(|| config.to_backup_value());
    let (traffic, history_files, watch_files) = {
        let dir = host.history_dir().current();
        let traffic = categories
            .contains(&BackupCategory::HistoryTraffic)
            .then(|| traffic_summary(&dir));
        let history_files = categories
            .contains(&BackupCategory::HistoryData)
            .then(|| collect_history_files(&dir))
            .transpose()?;
        let watch_files = categories
            .contains(&BackupCategory::Watch)
            .then(|| collect_watch_files(&dir))
            .transpose()?;
        (traffic, history_files, watch_files)
    };
    let bytes = transfer::export_package(
        settings,
        preferences,
        ExportOptions {
            app_version: env!("CARGO_PKG_VERSION"),
            now,
            device_name: &config.device_name,
            kind,
            categories,
            webdav,
            traffic,
            history_files,
            watch_files,
        },
    )
    .map_err(|error| argus_core::tr!("settings.webdav.error.build", error = error))?;
    if bytes.len() as u64 > MAX_PACKAGE_BYTES {
        return Err(argus_core::tr!("settings.webdav.error.packageTooLarge"));
    }
    Ok(bytes)
}

fn is_history_day_file(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    if stem.len() != 10
        || !stem.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return false;
    }
    matches!(ext, "hist" | "proc" | "idx" | "tail" | "tail1" | "roll")
}

fn is_watch_file(name: &str) -> bool {
    name == "process-watch.jsonl"
        || name
            .strip_prefix("program-watch.v")
            .and_then(|rest| rest.strip_suffix(".bin"))
            .is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
}

fn collect_files(
    dir: &Path,
    predicate: impl Fn(&str) -> bool,
    limit: usize,
) -> Result<Vec<BackupFile>, String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(Vec::new());
    };
    let mut total = 0usize;
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !predicate(&name) {
            continue;
        }
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let meta = entry
            .metadata()
            .map_err(|e| argus_core::tr!("settings.webdav.error.readHistory", error = e))?;
        if meta.len() as usize > limit {
            return Err(argus_core::tr!("settings.webdav.error.historyTooLarge"));
        }
        let bytes = std::fs::read(&path)
            .map_err(|e| argus_core::tr!("settings.webdav.error.readHistory", error = e))?;
        total += bytes.len();
        if total > 48 * 1024 * 1024 {
            return Err(argus_core::tr!("settings.webdav.error.historyTooLarge"));
        }
        files.push(BackupFile::from_bytes(name, &bytes));
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

fn collect_history_files(dir: &Path) -> Result<Vec<BackupFile>, String> {
    collect_files(dir, is_history_day_file, 48 * 1024 * 1024)
}

fn collect_watch_files(dir: &Path) -> Result<Vec<BackupFile>, String> {
    collect_files(dir, is_watch_file, 48 * 1024 * 1024)
}

/// Daily network traffic totals derived from recorded history frames.
pub fn traffic_summary(dir: &Path) -> Value {
    let Some((start, end)) = argus_core::history::range(dir) else {
        return json!({ "days": [] });
    };
    let keys = vec!["netSend".to_string(), "netReceive".to_string()];
    let series = argus_core::history::series(
        dir,
        start,
        end.saturating_add(argus_core::history::FRAME_MS),
        900_000,
        0,
        &keys,
    );
    let mut days: BTreeMap<(i32, u8, u8), (f64, f64, i64)> = BTreeMap::new();
    let send = series.series.get("netSend");
    let recv = series.series.get("netReceive");
    for i in 0..series.ts.len() {
        let ts = series.ts[i];
        let span = series.span[i].max(0);
        if span == 0 {
            continue;
        }
        let upload = send
            .and_then(|col| col.mean.get(i).copied().flatten())
            .unwrap_or(0.);
        let download = recv
            .and_then(|col| col.mean.get(i).copied().flatten())
            .unwrap_or(0.);
        if !upload.is_finite() && !download.is_finite() {
            continue;
        }
        let Ok(utc) = OffsetDateTime::from_unix_timestamp(ts.div_euclid(1000)) else {
            continue;
        };
        let offset = time::UtcOffset::local_offset_at(utc).unwrap_or(time::UtcOffset::UTC);
        let local = utc.to_offset(offset);
        let key = (local.year(), u8::from(local.month()), local.day());
        let entry = days.entry(key).or_default();
        let seconds = span as f64 / 1000.;
        if upload.is_finite() {
            entry.0 += upload * seconds;
        }
        if download.is_finite() {
            entry.1 += download * seconds;
        }
        entry.2 = entry.2.saturating_add(span);
    }
    let days: Vec<Value> = days
        .into_iter()
        .map(|((year, month, day), (upload, download, recorded_ms))| {
            json!({
                "year": year,
                "month": month,
                "day": day,
                "upload": upload,
                "download": download,
                "recordedMs": recorded_ms,
            })
        })
        .collect();
    json!({ "days": days })
}

async fn list_remote_raw(
    client: &reqwest::Client,
    config: &WebDavConfig,
) -> Result<Vec<String>, String> {
    let dir = normalize_remote_dir(&config.remote_dir);
    let url = dav_url(config, &dir)?;
    let response = auth(
        client
            .request(reqwest::Method::from_bytes(b"PROPFIND").unwrap(), url)
            .header("Depth", "1")
            .body(propfind_body()),
        config,
    )
    .send()
    .await
    .map_err(request_error)?;
    let status = response.status();
    if !status.is_success() && status.as_u16() != 207 {
        return Err(status_error(status));
    }
    let text = response.text().await.map_err(request_error)?;
    let doc = roxmltree::Document::parse(&text)
        .map_err(|_| argus_core::tr!("settings.webdav.error.listParse"))?;
    let mut names = Vec::new();
    for response in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "response")
    {
        let href = response
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "href")
            .and_then(|n| n.text())
            .unwrap_or("");
        let name = percent_decode(href.trim_end_matches('/').rsplit('/').next().unwrap_or(""));
        if argus_app::webdav::parse_backup_file_name(&name).is_some() && !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn list_remote(config: &WebDavConfig) -> Result<Vec<RemoteBackup>, String> {
    config.validate(true)?;
    let names = crate::async_runtime::block_on(async {
        let client = client()?;
        ensure_directory(&client, config).await?;
        let names = list_remote_raw(&client, config).await?;
        let dir = normalize_remote_dir(&config.remote_dir);
        let mut out = Vec::new();
        for name in names {
            let Some(parsed) = argus_app::webdav::parse_backup_file_name(&name) else {
                continue;
            };
            let mut size = None;
            let mut modified = None;
            if let Ok(url) = dav_url(config, &remote_path(&dir, &name)) {
                if let Ok(resp) = auth(
                    client
                        .request(reqwest::Method::from_bytes(b"PROPFIND").unwrap(), url)
                        .header("Depth", "0")
                        .body(propfind_body()),
                    config,
                )
                .send()
                .await
                {
                    if let Ok(text) = resp.text().await {
                        if let Ok(doc) = roxmltree::Document::parse(&text) {
                            size = doc
                                .descendants()
                                .find(|n| {
                                    n.is_element() && n.tag_name().name() == "getcontentlength"
                                })
                                .and_then(|n| n.text())
                                .and_then(|t| t.trim().parse::<u64>().ok());
                            modified = doc
                                .descendants()
                                .find(|n| {
                                    n.is_element() && n.tag_name().name() == "getlastmodified"
                                })
                                .and_then(|n| n.text())
                                .map(str::to_owned);
                        }
                    }
                }
            }
            out.push(RemoteBackup {
                name: parsed.name,
                device: parsed.device,
                manual: parsed.manual,
                size,
                modified,
                sort_key: parsed.sort_key,
            });
        }
        out.sort_by(|a, b| {
            b.sort_key
                .cmp(&a.sort_key)
                .then_with(|| b.name.cmp(&a.name))
        });
        Ok::<Vec<RemoteBackup>, String>(out)
    })?;
    Ok(names)
}

pub fn download_remote(config: &WebDavConfig, name: &str) -> Result<Vec<u8>, String> {
    config.validate(true)?;
    if argus_app::webdav::parse_backup_file_name(name).is_none() {
        return Err(argus_core::tr!("settings.webdav.error.invalidName"));
    }
    crate::async_runtime::block_on(async {
        let client = client()?;
        let dir = normalize_remote_dir(&config.remote_dir);
        let url = dav_url(config, &remote_path(&dir, name))?;
        let response = auth(client.get(url), config)
            .send()
            .await
            .map_err(request_error)?;
        let status = response.status();
        if !status.is_success() {
            return Err(status_error(status));
        }
        if let Some(len) = response.content_length()
            && len > MAX_PACKAGE_BYTES
        {
            return Err(argus_core::tr!("settings.webdav.error.remoteTooLarge"));
        }
        let bytes = response.bytes().await.map_err(request_error)?;
        if bytes.len() as u64 > MAX_PACKAGE_BYTES {
            return Err(argus_core::tr!("settings.webdav.error.remoteTooLarge"));
        }
        Ok(bytes.to_vec())
    })
}

pub fn delete_remote(config: &WebDavConfig, name: &str) -> Result<(), String> {
    config.validate(true)?;
    if argus_app::webdav::parse_backup_file_name(name).is_none() {
        return Err(argus_core::tr!("settings.webdav.error.invalidName"));
    }
    crate::async_runtime::block_on(async {
        let client = client()?;
        let dir = normalize_remote_dir(&config.remote_dir);
        let url = dav_url(config, &remote_path(&dir, name))?;
        let response = auth(client.delete(url), config)
            .send()
            .await
            .map_err(request_error)?;
        let status = response.status();
        if status.is_success() || status.as_u16() == 204 {
            Ok(())
        } else {
            Err(status_error(status))
        }
    })
}

fn safe_rel_name(name: &str, history: bool) -> bool {
    if history {
        is_history_day_file(name)
    } else {
        is_watch_file(name)
    }
}

fn write_restored_files(dir: &Path, files: &[BackupFile], history: bool) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)
        .map_err(|e| argus_core::tr!("settings.webdav.error.historyDir", error = e))?;
    for file in files {
        if !safe_rel_name(&file.name, history) {
            return Err(argus_core::tr!("settings.webdav.error.invalidHistoryName"));
        }
        let bytes = file
            .bytes()
            .ok_or_else(|| argus_core::tr!("settings.webdav.error.corruptHistory"))?;
        let target = dir.join(&file.name);
        let temp = target.with_extension(format!("{}.restore-tmp", std::process::id()));
        std::fs::write(&temp, bytes)
            .map_err(|e| argus_core::tr!("settings.webdav.error.writeHistory", error = e))?;
        std::fs::rename(&temp, &target).map_err(|e| {
            let _ = std::fs::remove_file(&temp);
            argus_core::tr!("settings.webdav.error.writeHistory", error = e)
        })?;
    }
    Ok(())
}

/// Writes the history-related categories of a package into the history folder.
pub fn restore_history(
    host: &Host,
    imported: &ImportedConfig,
    categories: &[BackupCategory],
) -> Result<(), String> {
    let dir = host.history_dir().current();
    if categories.contains(&BackupCategory::HistoryData) {
        write_restored_files(&dir, &imported.history_files, true)?;
    }
    if categories.contains(&BackupCategory::Watch) {
        write_restored_files(&dir, &imported.watch_files, false)?;
    }
    if categories.contains(&BackupCategory::HistoryTraffic)
        && let Some(traffic) = &imported.traffic
    {
        std::fs::create_dir_all(&dir)
            .map_err(|e| argus_core::tr!("settings.webdav.error.historyDir", error = e))?;
        let bytes = serde_json::to_vec_pretty(traffic)
            .map_err(|e| argus_core::tr!("settings.webdav.error.saveTraffic", error = e))?;
        let _ = std::fs::write(dir.join("traffic.json"), bytes);
    }
    Ok(())
}

/// Applies the WebDAV settings category from a backup package.
pub fn restore_webdav(host: &Host, imported: &ImportedConfig, categories: &[BackupCategory]) {
    if !categories.contains(&BackupCategory::WebDav) {
        return;
    }
    let Some(value) = &imported.webdav else {
        return;
    };
    let mut config = load_config(host);
    config.apply_backup_value(value);
    let _ = save_config(host, &mut config);
}
