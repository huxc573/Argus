//! Traffic totals integrated from recorded receive and send rates: raw
//! frames, merged minutes, gaps, local-day grouping and clipped windows.
use super::*;
use crate::hardware::{NicInfo, NicStats};
use std::sync::Arc;

const DAY: i64 = 20_737;

fn net_snapshot(ts: i64, rx: u64, tx: u64) -> Snapshot {
    let mut s = snapshot(ts, 1., Vec::new());
    s.hardware.nics = vec![NicStats {
        info: Arc::new(NicInfo {
            history_guid: "0123456789abcdef0123456789abcdef".into(),
            name: "Ethernet".into(),
            ..Default::default()
        }),
        rx,
        tx,
    }];
    s
}

#[test]
fn frames_integrate_upload_and_download_by_covered_time() {
    let dir = temp_dir("traffic-frames");
    let base = DAY * DAY_MS + 60_000;
    let mut rec = HistoryRecorder::new(dir.clone());
    // Six 5 s frames: 2000 B/s receive and 1000 B/s send, then 10 minutes empty.
    for f in 0..6 {
        rec.record(&net_snapshot(base + f * FRAME_MS, 2000, 1000));
    }
    drop(rec);
    let series = traffic_series(&dir, 0, i64::MAX);
    assert_eq!(series.bucket, TRAFFIC_BUCKET_MS);
    assert_eq!(series.buckets.len(), 1);
    let bucket = &series.buckets[0];
    assert_eq!(
        bucket.ts,
        base.div_euclid(TRAFFIC_BUCKET_MS) * TRAFFIC_BUCKET_MS
    );
    // The last recorded frame is still in the open window when the recorder stops.
    assert!(bucket.upload > 0. && bucket.download > 0.);
    assert_eq!(bucket.upload, bucket.download / 2.);
    assert!(bucket.recorded_ms > 0 && bucket.recorded_ms < 60_000);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn merged_minutes_keep_the_integrated_traffic() {
    let dir = temp_dir("traffic-merge");
    let base = DAY * DAY_MS + 3_600_000;
    let mut rec = HistoryRecorder::new(dir.clone());
    // 30 full frames (2.5 minutes): 4000 B/s receive, 1500 B/s send.
    for f in 0..30 {
        rec.record(&net_snapshot(base + f * FRAME_MS, 4000, 1500));
    }
    drop(rec);
    let raw = traffic_series(&dir, 0, i64::MAX);
    minute::merge(&dir, DAY, 20).unwrap();
    let merged = traffic_series(&dir, 0, i64::MAX);
    assert_eq!(merged.buckets.len(), raw.buckets.len());
    for (a, b) in raw.buckets.iter().zip(&merged.buckets) {
        assert_eq!(a.ts, b.ts);
        assert!(
            (a.upload - b.upload).abs() < a.upload * 0.01 + 10.0,
            "{a:?} {b:?}"
        );
        assert!(
            (a.download - b.download).abs() < a.download * 0.01 + 10.0,
            "{a:?} {b:?}"
        );
        assert_eq!(a.recorded_ms, b.recorded_ms);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn query_bounds_clip_traffic_and_empty_ranges_are_empty() {
    let dir = temp_dir("traffic-clip");
    let base = DAY * DAY_MS + 30_000;
    let mut rec = HistoryRecorder::new(dir.clone());
    for f in 0..12 {
        rec.record(&net_snapshot(base + f * FRAME_MS, 1000, 500));
    }
    drop(rec);
    let full = traffic_series(&dir, 0, i64::MAX);
    let cut = traffic_series(&dir, base + 20_000, i64::MAX);
    assert!(cut.buckets[0].upload < full.buckets[0].upload);
    assert!(cut.buckets[0].upload > 0.);
    assert!(traffic_series(&dir, 100, 100).buckets.is_empty());
    assert!(
        traffic_series(&dir, DAY * DAY_MS + DAY_MS, i64::MAX)
            .buckets
            .is_empty()
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn summary_groups_buckets_into_local_days_oldest_first() {
    let series = TrafficSeries {
        bucket: TRAFFIC_BUCKET_MS,
        buckets: vec![
            TrafficBucket {
                ts: 0,
                upload: 10.,
                download: 20.,
                recorded_ms: 900_000,
            },
            TrafficBucket {
                ts: TRAFFIC_BUCKET_MS * 95,
                upload: 1.,
                download: 2.,
                recorded_ms: 900_000,
            },
            TrafficBucket {
                ts: TRAFFIC_BUCKET_MS * 96,
                upload: 3.,
                download: 4.,
                recorded_ms: 900_000,
            },
        ],
    };
    // UTC+8: 16:00 UTC is local midnight of the next day.
    let summary = summarize_traffic(&series, |ts| {
        let local = ts + 8 * 3_600_000;
        let day = local.div_euclid(DAY_MS);
        Some((1970, 1, 1 + day as u8))
    });
    assert_eq!(summary.days.len(), 2);
    assert_eq!((summary.days[0].month, summary.days[0].day), (1, 1));
    assert_eq!(
        (summary.days[0].upload, summary.days[0].download),
        (10., 20.)
    );
    assert_eq!((summary.days[1].month, summary.days[1].day), (1, 2));
    assert_eq!((summary.days[1].upload, summary.days[1].download), (4., 6.));
    assert_eq!(summary.days[1].recorded_ms, 1_800_000);
}
