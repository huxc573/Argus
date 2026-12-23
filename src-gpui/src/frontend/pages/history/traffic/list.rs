//! The traffic list: recorded days, weeks or months, newest first, each with
//! upload, download, total and a bar in its magnitude's colour.
use super::*;

impl Desktop {
    pub(super) fn traffic_list_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let period = self.perf.history_traffic.period;
        let scale = self.perf.history_traffic.scale;
        let period_select = self.select(
            "traffic-period",
            label("history.traffic.period"),
            TrafficPeriod::ALL
                .iter()
                .map(|p| label(period_label_key(*p)))
                .collect(),
            TrafficPeriod::ALL.iter().position(|p| *p == period),
            false,
            |this, index, _, cx| {
                let period = TrafficPeriod::ALL[index];
                this.perf.history_traffic.period = period;
                this.prefs.set("history.trafficPeriod", period.key());
                cx.notify();
            },
            cx,
        );
        let scale_select = self.select(
            "traffic-scale",
            label("history.traffic.scale"),
            TrafficScale::ALL
                .iter()
                .map(|s| label(scale_label_key(*s)))
                .collect(),
            TrafficScale::ALL.iter().position(|s| *s == scale),
            false,
            |this, index, _, cx| {
                let scale = TrafficScale::ALL[index];
                this.perf.history_traffic.scale = scale;
                this.prefs.set("history.trafficScale", scale.key());
                cx.notify();
            },
            cx,
        );
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(theme::font(12.))
            .text_color(p.faint)
            .child(label("history.traffic.period"))
            .child(period_select)
            .child(div().w(px(6.)))
            .child(label("history.traffic.scale"))
            .child(scale_select)
            .into_any_element()
    }

    pub(super) fn traffic_list(
        &self,
        days: &[TrafficDay],
        now: i64,
        unit: ByteUnit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let period = self.perf.history_traffic.period;
        let scale = self.perf.history_traffic.scale;
        let mut entries = logic::aggregate(days, period);
        entries.reverse();
        let max = entries.iter().map(|entry| entry.total()).fold(0., f64::max);
        let today = local(now).map(|t| (t.year(), u8::from(t.month()), t.day()));
        let scroll = self.perf.history_traffic.list_scroll.clone();
        let mut rows: Vec<AnyElement> = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            let total = entry.total();
            let color = tier_color(logic::tier(total, unit));
            let fraction = logic::bar_fraction(total, max, scale);
            let is_today = today == Some(entry.start);
            let date = format!(
                "{:04}/{:02}/{:02}",
                entry.start.0, entry.start.1, entry.start.2
            );
            let detail = match period {
                TrafficPeriod::Day => {
                    let weekday = weekday_index(entry.start.0, entry.start.1, entry.start.2)
                        .map(weekday_name)
                        .unwrap_or_default();
                    if is_today {
                        format!("{weekday} · {}", label("history.picker.today"))
                    } else {
                        weekday
                    }
                }
                TrafficPeriod::Week | TrafficPeriod::Month => {
                    let end = format!("{:04}/{:02}/{:02}", entry.end.0, entry.end.1, entry.end.2);
                    tr!("format.range.dates", from = date, to = end)
                }
            };
            let date_text = match period {
                TrafficPeriod::Day => date,
                _ => detail.clone(),
            };
            let date_detail = match period {
                TrafficPeriod::Day => detail,
                _ => tr!("history.traffic.days", count = entry.days),
            };
            let row = div()
                .id(("traffic-row", index))
                .flex()
                .items_center()
                .h(px(42.))
                .px(px(20.))
                .border_b_1()
                .border_color(if index + 1 == entries.len() {
                    p.stroke.opacity(0.)
                } else {
                    p.stroke.opacity(0.55)
                })
                .when(is_today && period == TrafficPeriod::Day, |row| {
                    row.bg(p.accent.opacity(0.055))
                })
                .child(
                    div()
                        .w(px(210.))
                        .flex_shrink_0()
                        .flex()
                        .items_baseline()
                        .gap(px(8.))
                        .text_size(theme::font(13.))
                        .font_features(theme::tabular())
                        .child(
                            div()
                                .text_color(p.ink)
                                .font_weight(FontWeight::MEDIUM)
                                .child(date_text),
                        )
                        .child(
                            div()
                                .text_size(theme::font(11.5))
                                .text_color(p.faint)
                                .child(date_detail),
                        ),
                )
                .child(
                    div()
                        .w(px(132.))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(theme::font(13.))
                        .text_color(p.muted)
                        .font_features(theme::tabular())
                        .child(logic::format_bytes(entry.upload, unit)),
                )
                .child(
                    div()
                        .w(px(132.))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(theme::font(13.))
                        .text_color(p.muted)
                        .font_features(theme::tabular())
                        .child(logic::format_bytes(entry.download, unit)),
                )
                .child(
                    div()
                        .w(px(132.))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(theme::font(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .font_features(theme::tabular())
                        .child(logic::format_bytes(total, unit)),
                )
                .child(
                    div().flex_1().min_w_0().pl(px(26.)).pr(px(34.)).child(
                        div()
                            .h(px(12.))
                            .w_full()
                            .rounded(px(3.))
                            .overflow_hidden()
                            .bg(p.control_face)
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(fraction))
                                    .rounded(px(3.))
                                    .bg(color),
                            ),
                    ),
                );
            rows.push(row.into_any_element());
        }
        let empty = rows.is_empty();
        let rows = div()
            .id("traffic-rows")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .children(rows);
        let table = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(36.))
                    .px(px(20.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(p.stroke)
                    .bg(p.control.opacity(0.35))
                    .text_size(theme::font(11.5))
                    .text_color(p.muted)
                    .child(
                        div()
                            .w(px(210.))
                            .flex_shrink_0()
                            .child(label("history.traffic.date")),
                    )
                    .child(
                        div()
                            .w(px(132.))
                            .flex_shrink_0()
                            .text_right()
                            .child(label("history.traffic.upload")),
                    )
                    .child(
                        div()
                            .w(px(132.))
                            .flex_shrink_0()
                            .text_right()
                            .child(label("history.traffic.download")),
                    )
                    .child(
                        div()
                            .w(px(132.))
                            .flex_shrink_0()
                            .text_right()
                            .child(label("history.traffic.total")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px(26.))
                            .child(label("history.traffic.chart")),
                    ),
            )
            .when(empty, |table| {
                table.child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .px(px(24.))
                        .text_size(theme::font(13.))
                        .text_color(p.faint)
                        .child(label("history.picker.noRecord")),
                )
            })
            .when(!empty, |table| table.child(rows))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .h(px(42.))
                    .flex_shrink_0()
                    .px(px(20.))
                    .border_t_1()
                    .border_color(p.stroke)
                    .bg(p.control.opacity(0.25))
                    .text_size(theme::font(11.5))
                    .text_color(p.faint)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(14.))
                            .text_color(p.muted)
                            .child(label("history.traffic.tier"))
                            .children((0..5).map(|tier| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(div().size(px(8.)).rounded(px(2.)).bg(tier_color(tier)))
                                    .child(label(&format!("history.traffic.tier{tier}")))
                            })),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(label("history.traffic.estimate")),
                    ),
            );
        let _ = cx;
        table.into_any_element()
    }
}

fn period_label_key(period: TrafficPeriod) -> &'static str {
    match period {
        TrafficPeriod::Day => "history.traffic.periodDay",
        TrafficPeriod::Week => "history.traffic.periodWeek",
        TrafficPeriod::Month => "history.traffic.periodMonth",
    }
}

fn scale_label_key(scale: TrafficScale) -> &'static str {
    match scale {
        TrafficScale::Log => "history.traffic.scaleLog",
        TrafficScale::Linear => "history.traffic.scaleLinear",
    }
}
