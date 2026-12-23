//! Recorded traffic over local days: daily, weekly and monthly totals, a
//! list of rows and a month calendar. Readings are integrated from the
//! recorded network rates; the page shows what history already kept.
use std::time::Duration;

use argus_core::history::TrafficDay;
use argus_view_logic::traffic::{self as logic, TrafficPeriod, TrafficScale};
use argus_view_logic::units::{ByteUnit, ByteUnitExt};

use super::*;

mod calendar;
mod list;

/// Which of the traffic statistics' views is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::frontend) enum TrafficView {
    #[default]
    List,
    Calendar,
}

impl TrafficView {
    pub(in crate::frontend) const ALL: [Self; 2] = [Self::List, Self::Calendar];

    pub(in crate::frontend) const fn key(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Calendar => "calendar",
        }
    }

    pub(in crate::frontend) fn parse(key: &str) -> Self {
        match key {
            "calendar" => Self::Calendar,
            _ => Self::List,
        }
    }
}

/// The traffic statistics view's state: controls and the last read's time.
pub(in crate::frontend) struct TrafficState {
    pub(in crate::frontend) view: TrafficView,
    pub(in crate::frontend) period: TrafficPeriod,
    pub(in crate::frontend) scale: TrafficScale,
    /// The month shown in the calendar, `(year, month)`; today's month at first.
    pub(in crate::frontend) month: Option<(i32, u8)>,
    pub(in crate::frontend) restored: bool,
    /// When the daily totals were last asked for.
    pub(in crate::frontend) asked_at: Option<Instant>,
    pub(super) list_scroll: ScrollHandle,
}

impl Default for TrafficState {
    fn default() -> Self {
        Self {
            view: TrafficView::List,
            period: TrafficPeriod::Day,
            scale: TrafficScale::Log,
            month: None,
            restored: false,
            asked_at: None,
            list_scroll: ScrollHandle::new(),
        }
    }
}

const TRAFFIC_REFRESH: Duration = Duration::from_secs(30);

impl Desktop {
    pub(super) fn traffic_restore(&mut self) {
        if self.perf.history_traffic.restored {
            return;
        }
        let view = self
            .prefs
            .get::<String>("history.trafficView", "list".into());
        let period = self
            .prefs
            .get::<String>("history.trafficPeriod", "day".into());
        let scale = self
            .prefs
            .get::<String>("history.trafficScale", "log".into());
        let traffic = &mut self.perf.history_traffic;
        traffic.view = TrafficView::parse(&view);
        traffic.period = TrafficPeriod::parse(&period);
        traffic.scale = TrafficScale::parse(&scale);
        traffic.restored = true;
    }

    /// Opens the traffic statistics in the page bar.
    pub(in crate::frontend) fn open_history_traffic(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.perf.traffic_open {
            return;
        }
        self.perf.traffic_open = true;
        self.release_hidden_input_focus(window, cx);
        if self.nav.page == Page::History {
            self.load_history(window, cx);
        }
        cx.notify();
    }

    /// Asks for the daily totals while the traffic view is shown, at most
    /// once per few seconds.
    pub(super) fn traffic_load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.traffic_restore();
        if self.options.fixture.is_some() || self.awaits(&Answer::HistoryTraffic) {
            return;
        }
        let fresh = self
            .perf
            .history_traffic
            .asked_at
            .is_some_and(|at| at.elapsed() < TRAFFIC_REFRESH);
        if fresh && self.held.history_traffic.came() {
            return;
        }
        self.perf.history_traffic.asked_at = Some(Instant::now());
        self.request(
            crate::app_command::AppCommand::HistoryTraffic,
            Some(Answer::HistoryTraffic),
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    pub(super) fn traffic_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.traffic_restore();
        let _ = window;
        let data = self.held.history_traffic.get().cloned();
        let days = data
            .as_ref()
            .map_or(&[][..], |summary| summary.days.as_slice());
        let now = self.history_now();
        if self.perf.history_traffic.month.is_none() {
            self.perf.history_traffic.month = Some(local_month(now));
        }
        let month = self
            .perf
            .history_traffic
            .month
            .unwrap_or_else(|| local_month(now));
        let view = self.perf.history_traffic.view;
        let unit = ByteUnit::load(&self.prefs);
        let p = self.nav.palette;
        let body = match view {
            TrafficView::List => self.traffic_list(days, now, unit, cx),
            TrafficView::Calendar => self.traffic_calendar(days, now, month, unit, cx),
        };
        div()
            .id("traffic-content")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(14.))
            .px(px(18.))
            .py(px(16.))
            .text_color(p.ink)
            .child(self.traffic_cards(days, now, month, unit))
            .child(self.traffic_toolbar(days, month, unit, cx))
            .child(body)
            .into_any_element()
    }

    fn traffic_cards(
        &self,
        days: &[TrafficDay],
        now: i64,
        month: (i32, u8),
        unit: ByteUnit,
    ) -> AnyElement {
        let p = self.nav.palette;
        let today = local(now).map(|t| (t.year(), u8::from(t.month()), t.day()));
        let today_day = today.and_then(|(y, m, d)| logic::day_of(days, y, m, d));
        let (today_upload, today_download) = today_day
            .map(|d| (d.upload, d.download))
            .unwrap_or((0., 0.));
        let summary = logic::month_summary(days, month.0, month.1);
        let (average, recorded) = logic::average_per_day(days);

        let today_tag =
            today.map_or_else(|| label("format.missing"), |(_, m, d)| month_day_text(m, d));
        let month_tag = month_tag(month);
        let card = |title: String, tag: String, number: String, unit_text: String| {
            div()
                .flex_1()
                .min_w_0()
                .h(px(88.))
                .px(px(15.))
                .py(px(11.))
                .rounded(px(8.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .flex()
                .flex_col()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(title)
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(p.stroke)
                                .text_size(theme::font(10.5))
                                .text_color(p.faint)
                                .child(tag),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(5.))
                        .child(
                            div()
                                .text_size(theme::font(25.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .font_features(theme::tabular())
                                .child(number),
                        )
                        .child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(unit_text),
                        ),
                )
        };
        let sub = |up: f64, down: f64| {
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .text_size(theme::font(11.5))
                .text_color(p.faint)
                .child(div().text_color(up_color()).child(format!(
                    "↑ {} {}",
                    label("history.traffic.upload"),
                    logic::format_bytes(up, unit)
                )))
                .child(div().text_color(down_color()).child(format!(
                    "↓ {} {}",
                    label("history.traffic.download"),
                    logic::format_bytes(down, unit)
                )))
        };
        let (today_number, today_unit) =
            split_unit(&logic::format_bytes(today_upload + today_download, unit));
        let today_card = card(
            label("history.traffic.today"),
            today_tag,
            today_number,
            today_unit,
        )
        .child(sub(today_upload, today_download));

        let month_total = summary.total().max(0.);
        let up_share = if month_total > 0. {
            (summary.upload / month_total).clamp(0., 1.) as f32
        } else {
            0.5
        };
        let (month_number, month_unit) = split_unit(&logic::format_bytes(month_total, unit));
        let month_card = card(
            label("history.traffic.month"),
            month_tag,
            month_number,
            month_unit,
        )
        .child(sub(summary.upload, summary.download))
        .child(
            div()
                .h(px(4.))
                .w_full()
                .rounded_full()
                .overflow_hidden()
                .bg(p.control_face)
                .flex()
                .child(div().h_full().w(relative(up_share)).bg(up_color()))
                .child(div().h_full().w(relative(1. - up_share)).bg(down_color())),
        );

        let (recorded_number, recorded_unit) =
            split_unit(&tr!("history.traffic.days", count = recorded));
        let recorded_card = card(
            label("history.traffic.recorded"),
            label("history.traffic.allRecords"),
            recorded_number,
            recorded_unit,
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .text_size(theme::font(11.5))
                .text_color(p.faint)
                .child(tr!(
                    "history.traffic.averagePerDay",
                    value = logic::format_bytes(average, unit)
                ))
                .child(match summary.peak {
                    Some((day, total)) => tr!(
                        "history.traffic.peakDay",
                        date = month_day_text(month.1, day),
                        value = logic::format_bytes(total, unit)
                    ),
                    None => label("format.missing"),
                }),
        );

        div()
            .flex()
            .gap(px(12.))
            .flex_shrink_0()
            .child(today_card)
            .child(month_card)
            .child(recorded_card)
            .into_any_element()
    }

    fn traffic_toolbar(
        &self,
        days: &[TrafficDay],
        month: (i32, u8),
        unit: ByteUnit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let view = self.perf.history_traffic.view;
        let tabs = self.segments(
            "traffic-view",
            TrafficView::ALL
                .into_iter()
                .map(|mode| {
                    (
                        label(match mode {
                            TrafficView::List => "history.traffic.list",
                            TrafficView::Calendar => "history.traffic.calendar",
                        }),
                        Some(match mode {
                            TrafficView::List => "ListIcon",
                            TrafficView::Calendar => "CalendarRangeIcon",
                        }),
                        FrontendAction::TrafficView(mode),
                        view == mode,
                    )
                })
                .collect(),
            cx,
        );
        let right = match view {
            TrafficView::List => self.traffic_list_controls(cx),
            TrafficView::Calendar => self.traffic_calendar_controls(days, month, unit, cx),
        };
        let _ = p;
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(34.))
            .flex_shrink_0()
            .child(tabs)
            .child(right)
            .into_any_element()
    }

    pub(super) fn traffic_shift_month(&mut self, by: i32) {
        let current = self
            .perf
            .history_traffic
            .month
            .unwrap_or_else(|| local_month(self.history_now()));
        self.perf.history_traffic.month = Some(shift_month(current, by));
    }

    pub(super) fn traffic_go_today(&mut self) {
        self.perf.history_traffic.month = Some(local_month(self.history_now()));
    }
}

/// A total formatted as its number and unit, for a large figure beside a
/// small unit.
fn split_unit(text: &str) -> (String, String) {
    match text.rsplit_once(' ') {
        Some((number, unit)) => (number.to_owned(), unit.to_owned()),
        None => (text.to_owned(), String::new()),
    }
}

fn up_color() -> Hsla {
    rgb(0x9b8cff).into()
}

fn down_color() -> Hsla {
    rgb(0x4fd18b).into()
}

fn tier_color(tier: u8) -> Hsla {
    match tier {
        0 => rgb(0x4cc2ff).into(),
        1 => rgb(0x4fd18b).into(),
        2 => rgb(0xf4b446).into(),
        3 => rgb(0xff7a6b).into(),
        _ => rgb(0xe0485a).into(),
    }
}

fn month_token(month: u8) -> String {
    label("format.monthNames")
        .split_whitespace()
        .nth(usize::from(month.saturating_sub(1)))
        .map_or_else(|| month.to_string(), str::to_owned)
}

fn month_day_text(month: u8, day: u8) -> String {
    tr!("format.monthDay", month = month_token(month), day = day)
}

fn month_tag((year, month): (i32, u8)) -> String {
    tr!(
        "history.picker.month",
        year = year,
        month = month_token(month)
    )
}

fn local_month(ts: i64) -> (i32, u8) {
    local(ts).map_or((1970, 1), |t| (t.year(), u8::from(t.month())))
}

pub(super) fn month_days(year: i32, month: u8) -> Option<(time::Date, u8)> {
    let month = time::Month::try_from(month).ok()?;
    let first = time::Date::from_calendar_date(year, month, 1).ok()?;
    Some((first, month.length(year)))
}

pub(super) fn shift_month((year, month): (i32, u8), by: i32) -> (i32, u8) {
    let index = year * 12 + i32::from(month) - 1 + by;
    (index.div_euclid(12), (index.rem_euclid(12) + 1) as u8)
}

fn weekday_index(year: i32, month: u8, day: u8) -> Option<usize> {
    let month = time::Month::try_from(month).ok()?;
    let date = time::Date::from_calendar_date(year, month, day).ok()?;
    Some(usize::from(date.weekday().number_days_from_monday()))
}

fn weekday_name(index: usize) -> String {
    label("history.picker.weekdays")
        .split_whitespace()
        .nth(index)
        .unwrap_or_default()
        .to_owned()
}
