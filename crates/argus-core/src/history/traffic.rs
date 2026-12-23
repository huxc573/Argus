//! Recorded network throughput summarized as daily upload and download totals.
//!
//! History stores receive and send rates (bytes per second), not cumulative
//! byte counters. A day's traffic is therefore integrated over the time the
//! recordings cover: each frame's rate times its span, or each minute's mean
//! rate times its coverage intervals. Time not recorded (paused, gaps, or the
//! machine off) contributes nothing. Totals are grouped into local calendar
//! days by the caller, since history files are partitioned by UTC day.
use super::*;

/// Bucket width used to return integrated traffic before local-day grouping.
/// It divides every current timezone offset and every local day evenly.
pub const TRAFFIC_BUCKET_MS: i64 = 15 * 60_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrafficBucket {
    /// Start of the bucket, Unix ms.
    pub ts: i64,
    /// Bytes sent while recorded in the bucket.
    pub upload: f64,
    /// Bytes received while recorded in the bucket.
    pub download: f64,
    /// Time with network readings in the bucket.
    pub recorded_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TrafficSeries {
    pub bucket: i64,
    pub buckets: Vec<TrafficBucket>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrafficDay {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub upload: f64,
    pub download: f64,
    pub recorded_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TrafficSummary {
    pub days: Vec<TrafficDay>,
}

#[derive(Default)]
struct BucketAcc {
    upload: f64,
    download: f64,
    recorded_ms: i64,
}

fn add_interval(
    buckets: &mut BTreeMap<i64, BucketAcc>,
    from: i64,
    to: i64,
    upload: f64,
    download: f64,
) {
    if from >= to || (!upload.is_finite() && !download.is_finite()) {
        return;
    }
    let mut at = from;
    while at < to {
        let bucket = at.div_euclid(TRAFFIC_BUCKET_MS) * TRAFFIC_BUCKET_MS;
        let end = to.min(bucket.saturating_add(TRAFFIC_BUCKET_MS));
        let duration = end - at;
        let entry = buckets.entry(bucket).or_default();
        entry.recorded_ms = entry.recorded_ms.saturating_add(duration);
        let seconds = duration as f64 / 1000.0;
        if upload.is_finite() {
            entry.upload += upload * seconds;
        }
        if download.is_finite() {
            entry.download += download * seconds;
        }
        at = end;
    }
}

/// Integrates the recorded receive and send rates between `from` and `to` into
/// fifteen-minute UTC buckets. Only buckets with recorded network readings are
/// returned.
pub fn traffic_series(dir: &Path, from: i64, to: i64) -> TrafficSeries {
    let _read = maintenance::PUBLICATION
        .read()
        .unwrap_or_else(|e| e.into_inner());
    if from >= to {
        return TrafficSeries {
            bucket: TRAFFIC_BUCKET_MS,
            ..Default::default()
        };
    }
    let first_day = from.div_euclid(DAY_MS);
    let last_day = (to - 1).div_euclid(DAY_MS);
    let mut buckets: BTreeMap<i64, BucketAcc> = BTreeMap::new();
    for (day, path, idx) in indexes_in(dir, first_day, last_day) {
        let day_from = from.max(day * DAY_MS);
        let day_to = to.min((day + 1) * DAY_MS);
        if day_from >= day_to {
            continue;
        }
        let upload_index = idx.catalog.by_key.get("netSend").copied();
        let download_index = idx.catalog.by_key.get("netReceive").copied();
        if upload_index.is_none() && download_index.is_none() {
            continue;
        }
        let Some(d) = DayRead::open(&path, day, idx.clone(), day_from, day_to, false) else {
            continue;
        };
        match idx.version {
            VERSION => {
                let want = [
                    upload_index.unwrap_or(usize::MAX),
                    download_index.unwrap_or(usize::MAX),
                ];
                d.visit_v5_system_frames(&want, false, |ts, span, values| {
                    let upload = values.first().copied().unwrap_or(f64::NEG_INFINITY);
                    let download = values.get(1).copied().unwrap_or(f64::NEG_INFINITY);
                    let start = ts.max(day_from);
                    let end = ts.saturating_add(span).min(day_to);
                    add_interval(&mut buckets, start, end, upload, download);
                });
            }
            MINUTE_VERSION => {
                d.visit_v6_system_minutes_with_coverage(|minute| {
                    let upload = upload_index.map_or(f64::NEG_INFINITY, |j| {
                        minute.bands.get(j).map_or(f64::NEG_INFINITY, Band::value)
                    });
                    let download = download_index.map_or(f64::NEG_INFINITY, |j| {
                        minute.bands.get(j).map_or(f64::NEG_INFINITY, Band::value)
                    });
                    for &(a, b) in &minute.coverage {
                        add_interval(
                            &mut buckets,
                            a.max(day_from),
                            b.min(day_to),
                            upload,
                            download,
                        );
                    }
                });
            }
            V4_VERSION => {
                for i in d.range.clone() {
                    let Some(row) = d.row(i) else { continue };
                    let Reading::Minute(ts, bands) = row else {
                        continue;
                    };
                    let Some(minute) = d.minute(i) else {
                        continue;
                    };
                    let upload = upload_index.map_or(f64::NEG_INFINITY, |j| {
                        bands.get(j).map_or(f64::NEG_INFINITY, Band::value)
                    });
                    let download = download_index.map_or(f64::NEG_INFINITY, |j| {
                        bands.get(j).map_or(f64::NEG_INFINITY, Band::value)
                    });
                    for (a, b) in minute.intervals() {
                        add_interval(
                            &mut buckets,
                            a.max(day_from),
                            b.min(day_to),
                            upload,
                            download,
                        );
                    }
                    let _ = ts;
                }
            }
            _ => {
                for i in d.range.clone() {
                    let Some(row) = d.row(i) else { continue };
                    let upload = upload_index.map_or(f64::NEG_INFINITY, |j| row.get(j));
                    let download = download_index.map_or(f64::NEG_INFINITY, |j| row.get(j));
                    let start = row.ts().max(day_from);
                    let end = row.ts().saturating_add(row.span()).min(day_to);
                    add_interval(&mut buckets, start, end, upload, download);
                }
            }
        }
    }
    TrafficSeries {
        bucket: TRAFFIC_BUCKET_MS,
        buckets: buckets
            .into_iter()
            .filter(|(_, acc)| acc.recorded_ms > 0)
            .map(|(ts, acc)| TrafficBucket {
                ts,
                upload: acc.upload,
                download: acc.download,
                recorded_ms: acc.recorded_ms,
            })
            .collect(),
    }
}

/// Groups traffic buckets into local calendar days, as `date_of` maps each
/// bucket's start to its `(year, month, day)`. Days are returned oldest first.
pub fn summarize_traffic(
    series: &TrafficSeries,
    date_of: impl Fn(i64) -> Option<(i32, u8, u8)>,
) -> TrafficSummary {
    let mut days: BTreeMap<(i32, u8, u8), TrafficDay> = BTreeMap::new();
    for bucket in &series.buckets {
        let Some((year, month, day)) = date_of(bucket.ts) else {
            continue;
        };
        let entry = days.entry((year, month, day)).or_insert(TrafficDay {
            year,
            month,
            day,
            ..Default::default()
        });
        entry.upload += bucket.upload;
        entry.download += bucket.download;
        entry.recorded_ms = entry.recorded_ms.saturating_add(bucket.recorded_ms);
    }
    TrafficSummary {
        days: days.into_values().collect(),
    }
}
