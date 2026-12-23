//! The traffic calendar: one month of days, each with its total and a bar in
//! its magnitude's colour, beside the month's summary and range legend.
use super::*;

impl Desktop {
    pub(super) fn traffic_calendar_controls(
        &self,
        _days: &[TrafficDay],
        month: (i32, u8),
        _unit: ByteUnit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let arrow = |id: &'static str, glyph: &'static str, by: i32| {
            div()
                .id(id)
                .size(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover_strong))
                .child(icon(glyph, p.muted).size(px(14.)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.traffic_shift_month(by);
                    cx.notify();
                }))
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(theme::font(12.5))
            .text_color(p.ink)
            .child(arrow("traffic-month-prev", "ChevronLeft", -1))
            .child(
                div()
                    .h(px(30.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .border_1()
                    .border_color(p.stroke)
                    .bg(p.layer)
                    .font_features(theme::tabular())
                    .child(month_tag(month)),
            )
            .child(arrow("traffic-month-next", "ChevronRight", 1))
            .child(
                div()
                    .id("traffic-month-today")
                    .h(px(30.))
                    .px(px(11.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .border_1()
                    .border_color(p.stroke)
                    .bg(p.layer)
                    .text_size(theme::font(12.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.hover_strong))
                    .child(label("history.picker.today"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.traffic_go_today();
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    pub(super) fn traffic_calendar(
        &self,
        days: &[TrafficDay],
        now: i64,
        (year, month): (i32, u8),
        unit: ByteUnit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let Some((first, length)) = month_days(year, month) else {
            return div()
                .child(label("history.picker.error.empty"))
                .into_any_element();
        };
        let today =
            local(now).map(|t| time::Date::from_calendar_date(t.year(), t.month(), t.day()).ok());
        let today = today.flatten();
        let summary = logic::month_summary(days, year, month);
        let max = summary.peak.map_or(0., |(_, total)| total);
        let scale = self.perf.history_traffic.scale;
        let lead = usize::from(first.weekday().number_days_from_monday());
        let mut cells: Vec<AnyElement> = Vec::with_capacity(42);
        for _ in 0..lead {
            cells.push(div().h(px(78.)).into_any_element());
        }
        for day in 1..=length {
            let date = time::Date::from_calendar_date(year, first.month(), day).ok();
            let data = logic::day_of(days, year, month, day);
            let total = data.map_or(0., |d| d.upload + d.download);
            let is_today = date.is_some() && date == today;
            let is_future = today.is_some() && date.is_some_and(|d| d > today.unwrap());
            let tier = logic::tier(total, unit);
            let color = tier_color(tier);
            let fraction = logic::bar_fraction(total, max, scale);
            let weekend = date.is_some_and(|d| {
                matches!(d.weekday(), time::Weekday::Saturday | time::Weekday::Sunday)
            });
            let number_color = if is_today {
                p.accent
            } else if is_future {
                p.faint
            } else if weekend {
                p.muted
            } else {
                p.ink
            };
            let mut head = div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(theme::font(12.))
                .font_features(theme::tabular())
                .child(
                    div()
                        .text_color(number_color)
                        .font_weight(if is_today {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .child(day.to_string()),
                );
            if is_today {
                head = head.child(
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(p.accent.opacity(0.16))
                        .text_color(p.accent)
                        .text_size(theme::font(10.))
                        .child(label("history.picker.today")),
                );
            }
            let amount = match data {
                _ if is_future => div().into_any_element(),
                Some(day) if day.recorded_ms > 0 => div()
                    .text_size(theme::font(11.5))
                    .text_color(p.muted)
                    .font_features(theme::tabular())
                    .child(logic::format_bytes(total, unit))
                    .into_any_element(),
                _ => div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("history.picker.noRecord"))
                    .into_any_element(),
            };
            let bar = div()
                .h(px(5.))
                .w_full()
                .rounded_full()
                .bg(p.control_face)
                .when(data.is_some_and(|d| d.recorded_ms > 0), |bar| {
                    bar.child(
                        div()
                            .h_full()
                            .w(relative(fraction.max(0.05)))
                            .rounded_full()
                            .bg(color),
                    )
                });
            let cell = div()
                .h(px(78.))
                .min_w_0()
                .p(px(8.))
                .rounded(px(7.))
                .border_1()
                .border_color(if is_today {
                    p.accent.opacity(0.75)
                } else {
                    p.stroke.opacity(0.75)
                })
                .bg(if is_today {
                    p.accent.opacity(0.07)
                } else if weekend {
                    p.control.opacity(0.28)
                } else {
                    p.layer
                })
                .flex()
                .flex_col()
                .justify_between()
                .child(head)
                .child(amount)
                .child(bar);
            cells.push(cell.into_any_element());
        }
        let calendar = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .p(px(14.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div().grid().grid_cols(7).gap(px(7.)).h(px(22.)).children(
                    label("history.picker.weekdays")
                        .split_whitespace()
                        .map(|name| {
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(theme::font(11.5))
                                .text_color(p.faint)
                                .child(name.to_owned())
                        }),
                ),
            )
            .child(
                div()
                    .id("traffic-days")
                    .grid()
                    .grid_cols(7)
                    .gap(px(7.))
                    .children(cells),
            );

        let up_share = if summary.total() > 0. {
            (summary.upload / summary.total()).clamp(0., 1.) as f32
        } else {
            0.5
        };
        let (number, unit_text) = split_unit(&logic::format_bytes(summary.total(), unit));
        let peak = summary.peak.map_or_else(
            || label("format.missing"),
            |(day, total)| {
                tr!(
                    "history.traffic.peakDay",
                    date = month_day_text(month, day),
                    value = logic::format_bytes(total, unit)
                )
            },
        );
        let overview = div()
            .p(px(14.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("history.traffic.monthOverview")),
            )
            .child(
                div()
                    .mt(px(6.))
                    .flex()
                    .items_baseline()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(theme::font(27.))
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
            .child(
                div()
                    .mt(px(10.))
                    .h(px(6.))
                    .w_full()
                    .rounded_full()
                    .overflow_hidden()
                    .bg(p.control_face)
                    .flex()
                    .child(div().h_full().w(relative(up_share)).bg(up_color()))
                    .child(div().h_full().w(relative(1. - up_share)).bg(down_color())),
            )
            .child(
                div()
                    .mt(px(9.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(theme::font(11.5))
                    .text_color(p.faint)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().size(px(7.)).rounded(px(2.)).bg(up_color()))
                            .child(format!(
                                "{} {}",
                                label("history.traffic.upload"),
                                logic::format_bytes(summary.upload, unit)
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().size(px(7.)).rounded(px(2.)).bg(down_color()))
                            .child(format!(
                                "{} {}",
                                label("history.traffic.download"),
                                logic::format_bytes(summary.download, unit)
                            )),
                    ),
            )
            .child(div().my(px(10.)).h(px(1.)).bg(p.stroke))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(theme::font(11.5))
                    .text_color(p.muted)
                    .child(tr!(
                        "history.traffic.averagePerDay",
                        value = logic::format_bytes(summary.average(), unit)
                    ))
                    .child(peak),
            );

        let legend = div()
            .p(px(14.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("history.traffic.tier")),
            )
            .children((0..5).map(|tier| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(theme::font(11.5))
                    .text_color(p.muted)
                    .child(div().size(px(10.)).rounded(px(2.)).bg(tier_color(tier)))
                    .child(
                        div()
                            .text_color(p.faint)
                            .font_features(theme::tabular())
                            .child(label(&format!("history.traffic.tier{tier}"))),
                    )
            }));

        let side = div()
            .w(px(292.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(overview)
            .child(legend)
            .child(
                div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .line_height(relative(1.55))
                    .child(label("history.traffic.estimate")),
            );
        let _ = cx;
        div()
            .flex()
            .gap(px(14.))
            .flex_1()
            .min_h_0()
            .child(calendar)
            .child(side)
            .into_any_element()
    }
}
