//! Recorded traffic totals: grouping into daily, weekly and monthly rows,
//! magnitude tiers for the bar colours, and how figures are written.
use std::collections::BTreeMap;

use argus_core::history::TrafficDay;

use crate::regional::numeric;
use crate::units::{ByteUnit, GIGA, TERA};

/// One row of the traffic list.
#[derive(Clone, Debug, PartialEq)]
pub struct TrafficEntry {
    pub start: (i32, u8, u8),
    pub end: (i32, u8, u8),
    pub upload: f64,
    pub download: f64,
    pub recorded_ms: i64,
    pub days: u32,
}

impl TrafficEntry {
    pub fn total(&self) -> f64 {
        self.upload + self.download
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrafficPeriod {
    #[default]
    Day,
    Week,
    Month,
}

impl TrafficPeriod {
    pub const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    pub fn parse(key: &str) -> Self {
        match key {
            "week" => Self::Week,
            "month" => Self::Month,
            _ => Self::Day,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrafficScale {
    #[default]
    Log,
    Linear,
}

impl TrafficScale {
    pub const ALL: [Self; 2] = [Self::Log, Self::Linear];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Log => "log",
            Self::Linear => "linear",
        }
    }

    pub fn parse(key: &str) -> Self {
        match key {
            "linear" => Self::Linear,
            _ => Self::Log,
        }
    }
}

/// How much of the track a bar fills: logarithmically when chosen, so smaller
/// days stay visible beside the busiest; always a sliver while traffic is
/// positive.
pub fn bar_fraction(total: f64, max: f64, scale: TrafficScale) -> f32 {
    if !(total > 0. && max > 0. && total.is_finite() && max.is_finite()) {
        return 0.;
    }
    let ratio = (total.min(max) / max).clamp(0., 1.);
    let shown = match scale {
        TrafficScale::Linear => ratio,
        TrafficScale::Log => {
            let gb = (1u64 << 30) as f64;
            (1. + total.max(0.) / gb).ln() / (1. + max.max(1.) / gb).ln()
        }
    };
    shown.clamp(0.03, 1.) as f32
}

/// The colour tier of a day's total: 0–1 GB, 1–10 GB, 10–100 GB, 100 GB–1 TB,
/// above 1 TB.
pub fn tier(bytes: f64, unit: ByteUnit) -> u8 {
    let gb = unit.multiple(GIGA);
    let tib = unit.multiple(TERA);
    let bytes = bytes.max(0.);
    if bytes >= tib {
        4
    } else if bytes >= 100. * gb {
        3
    } else if bytes >= 10. * gb {
        2
    } else if bytes >= gb {
        1
    } else {
        0
    }
}

/// A figure with two decimals in the largest binary unit from MB on, e.g.
/// "7.21 GB", "950.00 MB".
pub fn format_bytes(bytes: f64, unit: ByteUnit) -> String {
    let bytes = bytes.max(0.);
    let gb = unit.multiple(GIGA);
    let mb = unit.multiple(crate::units::MEGA);
    let tb = unit.multiple(TERA);
    let (symbol, value) = if bytes >= tb {
        (unit.symbol(TERA), bytes / tb)
    } else if bytes >= gb {
        (unit.symbol(GIGA), bytes / gb)
    } else if bytes >= mb {
        (unit.symbol(crate::units::MEGA), bytes / mb)
    } else {
        (
            unit.symbol(crate::units::KILO),
            bytes / unit.multiple(crate::units::KILO),
        )
    };
    numeric(format!("{value:.2} {symbol}"))
}

fn date_of(day: &TrafficDay) -> Option<time::Date> {
    let month = time::Month::try_from(day.month).ok()?;
    time::Date::from_calendar_date(day.year, month, day.day).ok()
}

fn parts(date: time::Date) -> (i32, u8, u8) {
    (date.year(), u8::from(date.month()), date.day())
}

/// Groups recorded days into daily, Monday-based weekly or monthly rows,
/// oldest first. Days without traffic readings are left out.
pub fn aggregate(days: &[TrafficDay], period: TrafficPeriod) -> Vec<TrafficEntry> {
    let mut rows: BTreeMap<(i32, u8, u8), TrafficEntry> = BTreeMap::new();
    for day in days.iter().filter(|day| day.recorded_ms > 0) {
        let (key, start, end) = match period {
            TrafficPeriod::Day => {
                let date = (day.year, day.month, day.day);
                (date, date, date)
            }
            TrafficPeriod::Month => {
                let Some(date) = date_of(day) else { continue };
                let first = date.replace_day(1).unwrap_or(date);
                let last = time::Date::from_calendar_date(
                    day.year,
                    date.month(),
                    date.month().length(day.year),
                )
                .unwrap_or(date);
                (parts(first), parts(first), parts(last))
            }
            TrafficPeriod::Week => {
                let Some(date) = date_of(day) else { continue };
                let back = i64::from(date.weekday().number_days_from_monday());
                let Some(first) = date.checked_sub(time::Duration::days(back)) else {
                    continue;
                };
                let Some(last) = first.checked_add(time::Duration::days(6)) else {
                    continue;
                };
                (parts(first), parts(first), parts(last))
            }
        };
        let entry = rows.entry(key).or_insert_with(|| TrafficEntry {
            start,
            end,
            upload: 0.,
            download: 0.,
            recorded_ms: 0,
            days: 0,
        });
        entry.upload += day.upload;
        entry.download += day.download;
        entry.recorded_ms = entry.recorded_ms.saturating_add(day.recorded_ms);
        entry.days += 1;
    }
    rows.into_values().collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonthSummary {
    pub upload: f64,
    pub download: f64,
    pub recorded_ms: i64,
    pub days: u32,
    /// The busiest day of the month and its total.
    pub peak: Option<(u8, f64)>,
}

impl MonthSummary {
    pub fn total(&self) -> f64 {
        self.upload + self.download
    }

    pub fn average(&self) -> f64 {
        if self.days > 0 {
            self.total() / f64::from(self.days)
        } else {
            0.
        }
    }
}

pub fn month_summary(days: &[TrafficDay], year: i32, month: u8) -> MonthSummary {
    let mut out = MonthSummary::default();
    for day in days
        .iter()
        .filter(|day| day.year == year && day.month == month && day.recorded_ms > 0)
    {
        out.upload += day.upload;
        out.download += day.download;
        out.recorded_ms = out.recorded_ms.saturating_add(day.recorded_ms);
        out.days += 1;
        let total = day.upload + day.download;
        if out.peak.is_none_or(|(_, peak)| total > peak) {
            out.peak = Some((day.day, total));
        }
    }
    out
}

/// Totals of one calendar day, when recorded.
pub fn day_of(days: &[TrafficDay], year: i32, month: u8, day: u8) -> Option<TrafficDay> {
    days.iter()
        .find(|d| d.year == year && d.month == month && d.day == day && d.recorded_ms > 0)
        .copied()
}

/// Whole-recorded-days average (the totals of every day with readings).
pub fn average_per_day(days: &[TrafficDay]) -> (f64, u32) {
    let mut total = 0.;
    let mut count = 0u32;
    for day in days.iter().filter(|day| day.recorded_ms > 0) {
        total += day.upload + day.download;
        count += 1;
    }
    (
        if count > 0 {
            total / f64::from(count)
        } else {
            0.
        },
        count,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::ByteUnit;

    fn day(year: i32, month: u8, day: u8, upload: f64, download: f64) -> TrafficDay {
        TrafficDay {
            year,
            month,
            day,
            upload,
            download,
            recorded_ms: 60_000,
        }
    }

    #[test]
    fn tiers_follow_the_five_magnitude_bands() {
        let unit = ByteUnit::Traditional;
        let gb = unit.multiple(GIGA);
        assert_eq!(tier(0., unit), 0);
        assert_eq!(tier(0.99 * gb, unit), 0);
        assert_eq!(tier(gb, unit), 1);
        assert_eq!(tier(10. * gb, unit), 2);
        assert_eq!(tier(100. * gb, unit), 3);
        assert_eq!(tier(unit.multiple(TERA), unit), 4);
    }

    #[test]
    fn logarithmic_bars_leave_room_for_small_days() {
        let gb = (1u64 << 30) as f64;
        assert_eq!(bar_fraction(0., 100. * gb, TrafficScale::Log), 0.);
        let small = bar_fraction(gb, 100. * gb, TrafficScale::Log);
        let linear = bar_fraction(gb, 100. * gb, TrafficScale::Linear);
        assert!(small > linear);
        assert_eq!(bar_fraction(100. * gb, 100. * gb, TrafficScale::Log), 1.);
        assert_eq!(bar_fraction(100. * gb, 100. * gb, TrafficScale::Linear), 1.);
    }

    #[test]
    fn periods_group_days_into_monday_weeks_and_calendar_months() {
        let days = vec![
            day(2026, 12, 20, 1., 2.), // Sunday
            day(2026, 12, 21, 3., 4.), // Monday
            day(2026, 12, 23, 5., 6.),
            day(2027, 1, 1, 7., 8.),
        ];
        let weeks = aggregate(&days, TrafficPeriod::Week);
        assert_eq!(weeks.len(), 3);
        assert_eq!(weeks[0].start, (2026, 12, 14));
        assert_eq!(weeks[0].end, (2026, 12, 20));
        assert_eq!(weeks[1].start, (2026, 12, 21));
        assert_eq!(weeks[1].days, 2);
        assert_eq!(weeks[1].total(), 18.);
        let months = aggregate(&days, TrafficPeriod::Month);
        assert_eq!(months.len(), 2);
        assert_eq!(months[0].days, 3);
        assert_eq!(months[0].end, (2026, 12, 31));
        assert_eq!(months[1].start, (2027, 1, 1));
    }

    #[test]
    fn summaries_and_formatting() {
        let days = vec![
            day(2026, 12, 1, 1.5, 2.5),
            day(2026, 12, 2, 3., 4.),
            day(2026, 11, 30, 99., 1.),
        ];
        let summary = month_summary(&days, 2026, 12);
        assert_eq!(summary.days, 2);
        assert_eq!(summary.total(), 11.);
        assert_eq!(summary.peak, Some((2, 7.)));
        assert_eq!(month_summary(&days, 2026, 12).average(), 5.5);
        assert_eq!(day_of(&days, 2026, 12, 1).unwrap().download, 2.5);
        assert_eq!(average_per_day(&days).1, 3);
        let unit = ByteUnit::Traditional;
        assert_eq!(
            format_bytes(7.21 * unit.multiple(GIGA), unit),
            format!("{} GB", String::from("7.21"))
        );
        assert!(format_bytes(950. * unit.multiple(crate::units::MEGA), unit).ends_with(" MB"));
    }
}
