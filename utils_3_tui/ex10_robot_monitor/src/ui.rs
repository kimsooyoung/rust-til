//! The capstone renderer: `view(&mut App, &mut Frame)` builds the whole UI **from
//! state**.
//!
//! This is ex08's `view` rule applied at capstone scale: it reads the [`App`] and
//! builds widgets, contains **no business logic**, and decides nothing about what
//! the state should become. It takes `&mut App` purely so the Robot tab's
//! [`StatefulWidget`](ratatui::widgets::StatefulWidget)s (the subsystem
//! [`List`] and the joint [`Table`]) can be lent their render-time
//! [`ListState`](ratatui::widgets::ListState)/[`TableState`](ratatui::widgets::TableState)
//! by `&mut` — exactly the ex05/ex08 compromise. The `&mut` is **only** for lending
//! widget state; no field is *logically* mutated here (the cursor/scroll offset the
//! widget writes back is presentation state, not app logic), so the "view decides
//! nothing" rule still holds. The System tab needs no `&mut` and reads through a
//! shared borrow.
//!
//! ## Layout
//!
//! The canonical outer vertical split every lesson uses: a header
//! ([`Constraint::Length`]`(3)`), a [`Constraint::Min`]`(0)` body, and a footer
//! ([`Constraint::Length`]`(3)`). The body dispatches on [`App::tab`](crate::app::App::tab):
//!
//! * [`Tab::System`] → the live dashboard, arranged by *nested* layouts (the ex03
//!   technique) into CPU / per-core / memory / network / GPU / trend panels. Before
//!   the first snapshot it shows a tidy "waiting for first sample…" placeholder.
//! * [`Tab::Robot`] → a themed placeholder — the clean seam pass 2b fills in.
//!
//! ## Panic-free everywhere
//!
//! Percentages are clamped to `[0, 100]` *before* any `as u16` / `as u64` cast
//! (ratatui's [`Gauge::percent`](ratatui::widgets::Gauge::percent) asserts
//! `percent <= 100`); empty histories, an empty core list, and zero divisors are
//! all guarded; the trend chart derives its x-axis bounds from the uptime clock
//! (never from history min/max, which would be NaN on an empty series); and we
//! never raw-index a slice.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::symbols::{self, Marker};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Axis, Bar, BarChart, BarGroup, Cell, Chart, Dataset, Gauge, GraphType, LineGauge, List,
    ListItem, Paragraph, Row, Sparkline, Table, Tabs,
};

use crate::app::{App, Tab};
use crate::robot;
use crate::system::SystemSnapshot;

/// The sliding time window, in seconds, the trend chart shows. Mirrors the
/// pruning window in [`app`](crate::app); the x-axis bounds track `[t - WINDOW, t]`.
const CHART_WINDOW: f64 = 60.0;

/// Floor for the sparkline's dynamic auto-scale, in bytes/sec. Real throughput
/// swings over orders of magnitude, so we scale the strip to the current window
/// max each frame — but clamp that max up to at least this floor so an idle
/// (all-zero) window can't divide by zero or make one stray byte fill the strip.
/// 1 KiB/s reads as "quiet" rather than "broken".
const NET_SCALE_FLOOR: u64 = 1024;

/// Render the whole frame from `app`. The single entry point the loop calls.
///
/// Takes `&mut App` only to lend the Robot tab's stateful-widget state by `&mut`
/// (see the module docs). The header and footer read through the shared reborrow
/// `&*app`; only the body's Robot branch takes the `&mut`.
pub fn view(app: &mut App, frame: &mut Frame) {
    let area = frame.area();
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas(area);

    view_header(app, frame, header_area);
    view_body(app, frame, body_area);
    view_footer(app, frame, footer_area);
}

/// The top bar: a themed [`Tabs`] widget selected by the current tab, with the app
/// name and a live uptime readout folded into the panel title.
fn view_header(app: &App, frame: &mut Frame, area: Rect) {
    let uptime = app.start.elapsed().as_secs_f64();
    let title =
        format!("utils_3_tui \u{00b7} ex10 robot_monitor (capstone) \u{00b7} uptime {uptime:6.1}s");
    let block = app.theme.panel("\u{25c6}", &title);

    let titles: Vec<Line> = Tab::ALL
        .iter()
        .map(|t| Line::from(Span::raw(t.label())))
        .collect();

    let tabs = Tabs::new(titles)
        .block(block)
        .select(app.tab.index())
        .style(Style::default().fg(app.theme.text))
        .highlight_style(
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )
        .divider(Span::styled(" \u{00b7} ", app.theme.label_style()));

    frame.render_widget(tabs, area);
}

/// Dispatch the body on the current tab. Takes `&mut App` so the Robot branch can
/// lend its widget state; the System branch reborrows it shared.
fn view_body(app: &mut App, frame: &mut Frame, area: Rect) {
    match app.tab {
        Tab::System => view_system(app, frame, area),
        Tab::Robot => view_robot(app, frame, area),
    }
}

/// **System tab** — the live dashboard. If no snapshot has arrived yet, render a
/// tidy placeholder; otherwise lay the panels out with nested layouts.
fn view_system(app: &App, frame: &mut Frame, area: Rect) {
    let Some(snap) = app.system.as_ref() else {
        let block = app.theme.panel("\u{25cf}", "System");
        let line = Line::from(Span::styled(
            "waiting for first sample\u{2026}",
            app.theme.label_style(),
        ))
        .alignment(Alignment::Center);
        frame.render_widget(Paragraph::new(line).block(block), area);
        return;
    };

    // Four bands: a top row (CPU gauge | per-core bars | memory line-gauge), a
    // network sparkline row, a GPU row, then the trend chart filling the rest.
    let [top, net_area, gpu_area, trend_area] = Layout::vertical([
        Constraint::Length(9),
        Constraint::Length(6),
        Constraint::Length(6),
        Constraint::Min(0),
    ])
    .areas(area);

    let [cpu_area, cores_area, mem_area] = Layout::horizontal([
        Constraint::Ratio(1, 3),
        Constraint::Ratio(1, 3),
        Constraint::Ratio(1, 3),
    ])
    .areas(top);

    view_cpu_gauge(app, frame, cpu_area, snap);
    view_per_core(app, frame, cores_area, snap);
    view_memory(app, frame, mem_area, snap);
    view_network(app, frame, net_area);
    view_gpu(app, frame, gpu_area, snap);
    view_trend(app, frame, trend_area);
}

/// **CPU% gauge**, recolored by severity. Clamp+round before the `as u16` cast
/// because [`Gauge::percent`](ratatui::widgets::Gauge::percent) asserts
/// `percent <= 100`.
fn view_cpu_gauge(app: &App, frame: &mut Frame, area: Rect, snap: &SystemSnapshot) {
    let cpu = snap.cpu_pct;
    let percent = cpu.round().clamp(0.0, 100.0) as u16;

    let gauge = Gauge::default()
        .block(app.theme.panel("\u{25cf}", "CPU load"))
        .gauge_style(app.theme.severity_style(cpu))
        .use_unicode(true)
        .percent(percent)
        .label(format!("{percent:>3}%"));

    frame.render_widget(gauge, area);
}

/// **Per-core BarChart** — one bar per real logical core (`c0`..`cN`). Each load
/// is clamped to `[0, 100]` and rounded to a `u64`. Labels are owned `String`s
/// kept alive in a `Vec` and borrowed as `&str` into the `(&str, u64)` tuple slice
/// (the ex06 idiom). An empty core list renders an empty group rather than
/// panicking.
fn view_per_core(app: &App, frame: &mut Frame, area: Rect, snap: &SystemSnapshot) {
    let block = app.theme.panel("\u{2588}", "Per-core load");

    let loads: Vec<u64> = snap
        .per_core
        .iter()
        .map(|&c| f64::from(c).clamp(0.0, 100.0).round() as u64)
        .collect();

    // Own the labels so the borrowed `&str` in the tuple slice outlives the call.
    let labels: Vec<String> = (0..loads.len()).map(|i| format!("c{i}")).collect();
    let data: Vec<(&str, u64)> = labels
        .iter()
        .zip(loads.iter())
        .map(|(label, &load)| (label.as_str(), load))
        .collect();

    let barchart = BarChart::default()
        .block(block)
        .data(data.as_slice())
        .bar_width(3)
        .bar_gap(1)
        .max(100)
        .bar_style(Style::default().fg(app.theme.secondary[0]))
        .value_style(
            Style::default()
                .fg(app.theme.base)
                .bg(app.theme.secondary[0])
                .add_modifier(Modifier::BOLD),
        );

    frame.render_widget(barchart, area);
}

/// **Memory LineGauge** — severity-colored via the current (non-deprecated)
/// [`LineGauge::filled_style`](ratatui::widgets::LineGauge::filled_style) /
/// [`unfilled_style`](ratatui::widgets::LineGauge::unfilled_style) pair.
/// [`LineGauge::ratio`](ratatui::widgets::LineGauge::ratio) takes `0.0..=1.0`, so
/// the percentage is divided by 100 and clamped defensively. The title carries the
/// GiB used/total and the percent.
fn view_memory(app: &App, frame: &mut Frame, area: Rect, snap: &SystemSnapshot) {
    let mem = snap.mem_pct;
    let ratio = (mem / 100.0).clamp(0.0, 1.0);

    let title = format!(
        "Memory {:>3.0}%  {} / {}",
        mem,
        format_gib(snap.mem_used_bytes),
        format_gib(snap.mem_total_bytes),
    );

    let line_gauge = LineGauge::default()
        .block(app.theme.panel("\u{25ac}", &title))
        .line_set(symbols::line::THICK)
        .filled_style(app.theme.severity_style(mem))
        .unfilled_style(Style::default().fg(app.theme.surface))
        .ratio(ratio)
        .label(format!("{mem:>3.0}%"));

    frame.render_widget(line_gauge, area);
}

/// **Network Sparkline** — the scrolling strip of recent rates.
/// [`Sparkline::data`](ratatui::widgets::Sparkline::data) takes a `&[u64]`; a
/// [`VecDeque`](std::collections::VecDeque) is not guaranteed contiguous and we
/// hold only a shared ref, so copy it into a `Vec` first. The scale is dynamic
/// (window max, floored at [`NET_SCALE_FLOOR`]) and the latest rate is shown in the
/// title via [`format_rate`].
fn view_network(app: &App, frame: &mut Frame, area: Rect) {
    let samples: Vec<u64> = app.net_history.iter().copied().collect();

    let scale = samples
        .iter()
        .copied()
        .max()
        .unwrap_or(0)
        .max(NET_SCALE_FLOOR);
    let latest = samples.last().copied().unwrap_or(0);

    let title = format!("Network throughput {}", format_rate(latest));

    let sparkline = Sparkline::default()
        .block(app.theme.panel("\u{2241}", &title))
        .data(&samples)
        .max(scale)
        .bar_set(symbols::bar::NINE_LEVELS)
        .style(Style::default().fg(app.theme.secondary[1]));

    frame.render_widget(sparkline, area);
}

/// **GPU panel** — the capstone addition.
///
/// If the latest snapshot carries a [`GpuSample`](crate::gpu::GpuSample), render a
/// utilization [`Gauge`] (recolored by severity, clamp+round before the cast) plus
/// a line with VRAM-in-use (human bytes, "n/a" when the driver doesn't report it)
/// and the GPU device name (from the sample, with a generic fallback). If `gpu` is
/// `None` — the [`NullGpu`](crate::gpu::NullGpu) path or a momentary sample miss —
/// render a tidy "GPU: not available" placeholder.
fn view_gpu(app: &App, frame: &mut Frame, area: Rect, snap: &SystemSnapshot) {
    let block = app.theme.panel("\u{25c9}", "GPU");

    let Some(gpu) = snap.gpu.as_ref() else {
        let line = Line::from(Span::styled("GPU: not available", app.theme.label_style()));
        frame.render_widget(Paragraph::new(line).block(block), area);
        return;
    };

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let [gauge_area, info_area] =
        Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).areas(inner);

    let util = gpu.utilization_pct;
    let percent = util.round().clamp(0.0, 100.0) as u16;
    let gauge = Gauge::default()
        .gauge_style(app.theme.severity_style(util))
        .use_unicode(true)
        .percent(percent)
        .label(format!("{percent:>3}%"));
    frame.render_widget(gauge, gauge_area);

    let name = gpu.name.as_deref().unwrap_or("GPU");
    let vram = match gpu.vram_in_use_bytes {
        Some(bytes) => format_bytes(bytes),
        None => "n/a".to_string(),
    };
    let info = Line::from(vec![
        Span::styled("device ", app.theme.label_style()),
        Span::styled(
            name.to_string(),
            Style::default()
                .fg(app.theme.text)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("   VRAM in use ", app.theme.label_style()),
        Span::styled(
            vram,
            Style::default()
                .fg(app.theme.text)
                .add_modifier(Modifier::BOLD),
        ),
    ]);
    frame.render_widget(Paragraph::new(info), info_area);
}

/// **CPU% + Mem% trend Chart** — two braille [`Dataset`]s over a sliding window.
/// Each history is copied into a contiguous `Vec` the dataset can borrow; an empty
/// series simply plots nothing. The y-axis is fixed `[0, 100]`; the x-axis bounds
/// come from the uptime **clock** (`[t - CHART_WINDOW, t]`), never from history
/// min/max, with a guard so the span is always positive even at startup.
fn view_trend(app: &App, frame: &mut Frame, area: Rect) {
    let t = app.start.elapsed().as_secs_f64();

    let cpu: Vec<(f64, f64)> = app.cpu_history.iter().copied().collect();
    let mem: Vec<(f64, f64)> = app.mem_history.iter().copied().collect();

    // Slide the x window with the clock (never from history). Guard a positive,
    // non-degenerate span at startup so the labels read sensibly.
    let x_min = (t - CHART_WINDOW).max(0.0);
    let x_max = (x_min + CHART_WINDOW).max(x_min + 1.0);

    let datasets = vec![
        Dataset::default()
            .name("CPU %")
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(app.theme.ok))
            .data(&cpu),
        Dataset::default()
            .name("Mem %")
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(app.theme.secondary[1]))
            .data(&mem),
    ];

    let x_axis = Axis::default()
        .title("t (s)")
        .style(app.theme.label_style())
        .bounds([x_min, x_max])
        .labels([
            Span::raw(format!("{x_min:.0}")),
            Span::raw(format!("{:.0}", (x_min + x_max) / 2.0)),
            Span::raw(format!("{x_max:.0}")),
        ]);

    let y_axis = Axis::default()
        .title("%")
        .style(app.theme.label_style())
        .bounds([0.0, 100.0])
        .labels([Span::raw("0"), Span::raw("50"), Span::raw("100")]);

    let chart = Chart::new(datasets)
        .block(
            app.theme
                .panel("\u{2197}", "CPU / Memory trend \u{00b7} green=CPU teal=Mem"),
        )
        .x_axis(x_axis)
        .y_axis(y_axis);

    frame.render_widget(chart, area);
}

/// **Robot tab** (pass 2b) — the live joint dashboard.
///
/// Before the first robot snapshot arrives, a tidy "waiting for robot telemetry…"
/// placeholder. Once data is flowing the body is a header line (active subsystem +
/// cursor `N/total`) over a horizontal split: a stateful subsystem [`List`] on the
/// left (cursor highlight + a green `●` marking the *active* row — the ex05
/// cursor-vs-active cue) and, on the right, the active subsystem's joint [`Table`]
/// stacked over a per-joint effort [`BarChart`], both severity-colored on effort.
///
/// Takes `&mut App` so the stateful list/table can be lent their
/// [`ListState`](ratatui::widgets::ListState)/[`TableState`](ratatui::widgets::TableState).
/// To keep the field borrows disjoint, each stateful piece is rendered by a helper
/// that takes only the exact sub-borrows it needs.
fn view_robot(app: &mut App, frame: &mut Frame, area: Rect) {
    // Placeholder until the first snapshot. Reborrow shared for the read.
    if app.robot.is_none() {
        let block = app.theme.panel("\u{2699}", "Robot");
        let line = Line::from(Span::styled(
            "waiting for robot telemetry\u{2026}",
            app.theme.label_style(),
        ))
        .alignment(Alignment::Center);
        frame.render_widget(Paragraph::new(line).block(block), area);
        return;
    }

    // A header band, then the list | (table / barchart) body.
    let [head_area, body_area] =
        Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(area);

    view_robot_header(&*app, frame, head_area);

    let [list_area, right_area] =
        Layout::horizontal([Constraint::Percentage(34), Constraint::Percentage(66)])
            .areas(body_area);

    view_robot_list(app, frame, list_area);

    let [table_area, bars_area] =
        Layout::vertical([Constraint::Percentage(60), Constraint::Percentage(40)])
            .areas(right_area);

    // These two read the active subsystem (immutably) and lend only the table state,
    // so the borrows stay disjoint.
    view_robot_table(app, frame, table_area);
    view_robot_effort_bars(&*app, frame, bars_area);
}

/// The Robot tab header line: the active subsystem name and the list cursor
/// `N / total` readout — showing the cursor-vs-active distinction at a glance (the
/// cursor can hover a different row than the loaded/active one).
fn view_robot_header(app: &App, frame: &mut Frame, area: Rect) {
    let total = app.robot_subsystem_count();
    let active_name = app
        .robot_active_subsystem()
        .map_or("-", |s| s.name.as_str());
    let cursor_display = match app.robot_list_state.selected() {
        Some(index) if total > 0 => (index + 1).to_string(),
        _ => "-".to_string(),
    };

    let line = Line::from(vec![
        Span::styled("active ", app.theme.label_style()),
        Span::styled(
            active_name.to_string(),
            Style::default()
                .fg(app.theme.ok)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("   cursor ", app.theme.label_style()),
        Span::styled(
            format!("{cursor_display} / {total}"),
            Style::default()
                .fg(app.theme.text)
                .add_modifier(Modifier::BOLD),
        ),
    ]);

    frame.render_widget(Paragraph::new(line), area);
}

/// **Left pane — the stateful subsystem [`List`].** The cursor row gets the
/// reverse-video highlight; the *active* (loaded) row is marked with a green `●`
/// prefix and a green name, so cursor-vs-active is visible even when they differ
/// (ex05's two-cue idiom). Lends `&mut app.robot_list_state` so the widget persists
/// the cursor + scroll offset across frames.
fn view_robot_list(app: &mut App, frame: &mut Frame, area: Rect) {
    let theme = &app.theme;
    let block = theme.panel("\u{2630}", "Subsystems");
    let active = app.robot_active;

    let items: Vec<ListItem> = match app.robot.as_ref() {
        Some(snap) => snap
            .subsystems
            .iter()
            .enumerate()
            .map(|(index, sub)| {
                if index == active {
                    ListItem::new(Line::from(vec![
                        Span::styled(
                            "\u{25cf} ",
                            Style::default().fg(theme.ok).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            sub.name.clone(),
                            Style::default().fg(theme.ok).add_modifier(Modifier::BOLD),
                        ),
                    ]))
                } else {
                    // Two leading spaces align names under the active row's dot.
                    ListItem::new(Line::from(format!("  {}", sub.name)))
                }
            })
            .collect(),
        None => Vec::new(),
    };

    let list = List::new(items)
        .block(block)
        .highlight_style(
            Style::default()
                .fg(theme.base)
                .bg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");

    frame.render_stateful_widget(list, area, &mut app.robot_list_state);
}

/// **Right-top pane — the active subsystem's joint [`Table`].** Columns Joint /
/// Position (rad) / Velocity (rad/s) / Effort (Nm); the **Effort** cell is recolored
/// by severity via [`Theme::severity_style`](crate::theme::Theme::severity_style),
/// fed the `[0,100]` mapping from [`robot::effort_severity`], so over-effort joints
/// glow yellow/red. Lends `&mut app.robot_table_state` for persistent selection +
/// scroll. An empty/absent active subsystem renders an empty table, not a panic.
fn view_robot_table(app: &mut App, frame: &mut Frame, area: Rect) {
    let theme = &app.theme;
    let title = match app.robot_active_subsystem() {
        Some(sub) => format!("{} \u{00b7} {} joints", sub.name, sub.joints.len()),
        None => "no subsystem".to_string(),
    };
    let block = theme.panel("\u{25a4}", &title);

    let header = Row::new([
        Cell::from("Joint"),
        Cell::from("Position (rad)"),
        Cell::from("Velocity (rad/s)"),
        Cell::from("Effort (Nm)"),
    ])
    .style(theme.title_style());

    let rows: Vec<Row> = match app.robot_active_subsystem() {
        Some(sub) => sub
            .joints
            .iter()
            .map(|j| {
                Row::new([
                    Cell::from(j.name.clone()),
                    Cell::from(format!("{:>8.3}", j.position)),
                    Cell::from(format!("{:>8.3}", j.velocity)),
                    // Severity-colored effort: map Nm → [0,100] then to the theme's
                    // severity style, so the threshold coloring reads at a glance.
                    Cell::from(format!("{:>7.2}", j.effort))
                        .style(theme.severity_style(robot::effort_severity(j.effort))),
                ])
            })
            .collect(),
        None => Vec::new(),
    };

    let widths = [
        Constraint::Length(18),
        Constraint::Length(14),
        Constraint::Length(16),
        Constraint::Length(12),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .block(block)
        .row_highlight_style(
            Style::default()
                .fg(theme.base)
                .bg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("\u{00bb} ");

    frame.render_stateful_widget(table, area, &mut app.robot_table_state);
}

/// **Right-bottom pane — per-joint effort [`BarChart`].** One bar per joint of the
/// active subsystem, each bar **individually** severity-colored (via a [`BarGroup`]
/// of styled [`Bar`]s — `BarChart`'s single `bar_style` can't vary per bar) on the
/// same effort→`[0,100]` mapping as the table, so the dataviz lesson shows the
/// thresholds in the robot context. The bar `max` is pinned to
/// [`robot::EFFORT_FULL_SCALE_NM`] (rounded) so bar heights are comparable across
/// frames and a CRIT joint visibly fills the strip. An empty subsystem renders no
/// bars rather than panicking.
fn view_robot_effort_bars(app: &App, frame: &mut Frame, area: Rect) {
    let theme = &app.theme;
    let block = theme.panel("\u{2588}", "Per-joint effort (Nm)");

    let Some(sub) = app.robot_active_subsystem() else {
        frame.render_widget(block, area);
        return;
    };

    // Short labels (j0..jN) keep the strip legible regardless of joint-name length;
    // they are owned here so the borrowed `&str` in each `Bar` outlives the call.
    let bars: Vec<Bar> = sub
        .joints
        .iter()
        .enumerate()
        .map(|(i, j)| {
            let value = j.effort.round().clamp(0.0, u64::MAX as f64) as u64;
            Bar::default()
                .value(value)
                .label(Line::from(format!("j{i}")))
                .style(theme.severity_style(robot::effort_severity(j.effort)))
                .value_style(Style::default().fg(theme.base).add_modifier(Modifier::BOLD))
        })
        .collect();

    // Pin the full-bar value to the effort full scale so heights are comparable.
    let max = robot::EFFORT_FULL_SCALE_NM
        .round()
        .clamp(1.0, u64::MAX as f64) as u64;

    let barchart = BarChart::default()
        .block(block)
        .data(BarGroup::default().bars(&bars))
        .bar_width(3)
        .bar_gap(1)
        .max(max);

    frame.render_widget(barchart, area);
}

/// The bottom bar: key hints as readable "chips" (the ex07 footer style) — each
/// key glyph is a bold accent on the theme's [`surface`](crate::theme::Theme::surface) background,
/// followed by its dim label.
fn view_footer(app: &App, frame: &mut Frame, area: Rect) {
    let block = app.theme.panel("\u{2328}", "keys");

    // Tab-local hints first (only on the Robot tab — the System tab has none), then
    // the global tab-switch + quit chips. Mirrors `event_to_action`'s contextuality.
    let mut hints: Vec<(&str, &str)> = Vec::new();
    if app.tab == Tab::Robot {
        hints.push(("\u{2191}/k", "up"));
        hints.push(("\u{2193}/j", "down"));
        hints.push(("Enter", "load"));
    }
    hints.push(("Tab/\u{2192}", "next"));
    hints.push(("BackTab/\u{2190}", "prev"));
    hints.push(("q/Esc/^C", "quit"));

    let chip_style = Style::default()
        .fg(app.theme.accent)
        .bg(app.theme.surface)
        .add_modifier(Modifier::BOLD);

    let mut spans: Vec<Span> = Vec::new();
    for (i, (key, label)) in hints.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("  \u{00b7}  ", app.theme.label_style()));
        }
        spans.push(Span::styled(format!(" {key} "), chip_style));
        spans.push(Span::styled(format!(" {label}"), app.theme.label_style()));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
}

/// Format a bytes-per-second rate into a compact human-readable string
/// (`B/s`, `KiB/s`, `MiB/s`, `GiB/s`). Binary (1024-based) units, matching how
/// `sysinfo` reports memory.
fn format_rate(bytes_per_sec: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes_per_sec as f64;
    if b < KIB {
        format!("{bytes_per_sec} B/s")
    } else if b < MIB {
        format!("{:.1} KiB/s", b / KIB)
    } else if b < GIB {
        format!("{:.1} MiB/s", b / MIB)
    } else {
        format!("{:.2} GiB/s", b / GIB)
    }
}

/// Format a byte count as gibibytes (binary units) for the memory label.
fn format_gib(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    format!("{:.1} GiB", bytes as f64 / GIB)
}

/// Format a byte count in compact human-readable binary units (`B`/`KiB`/`MiB`/
/// `GiB`), used for the GPU VRAM-in-use readout.
fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b < KIB {
        format!("{bytes} B")
    } else if b < MIB {
        format!("{:.1} KiB", b / KIB)
    } else if b < GIB {
        format!("{:.1} MiB", b / MIB)
    } else {
        format!("{:.2} GiB", b / GIB)
    }
}
