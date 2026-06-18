//! # ex09 — An **async** event loop: `tokio::select!` over many input sources
//!
//! ex08 introduced the architecture: `Event → Action → App::update → view`, a
//! one-way data flow with [`App::update`] as the single mutation site. Its loop
//! was *synchronous* and blocked on exactly one thing — `event::poll` waited up
//! to `TICK` for a keystroke, and a timeout was synthesized into a tick. That is
//! fine when the keyboard is the only source. The moment a **second** source
//! arrives (a periodic redraw clock, live telemetry pushed from a background
//! task, an IPC socket), a blocking `poll`/`read` can no longer serve them all:
//! it can only wait on one thing at a time, and waiting on the keyboard means
//! *not* noticing the telemetry until the next keystroke.
//!
//! This lesson keeps **ex08's architecture byte-for-byte** — an [`App`] owning
//! all state plus [`App::should_quit`], an [`Action`] enum as the sole vocabulary
//! of change, [`App::update`] as the only place state mutates, and a pure-ish
//! [`view`] — and shows that the *same* architecture cleanly **absorbs async
//! input**. The only thing that changes is the loop: a blocking `poll` becomes a
//! [`tokio::select!`] that awaits **three** sources concurrently and funnels each
//! into the very same `Action`/`update` pipeline.
//!
//! ## Why async here (the real-time-adjacent motivation)
//!
//! A blocking `poll`/`read` loop can wait on **one** thing. [`tokio::select!`]
//! awaits **many** futures at once and wakes on whichever is ready first, with no
//! busy-polling and without blocking the render. For a monitor whose eventual
//! data source is live robot/IPC telemetry, this is the right shape: the UI must
//! stay responsive to the keyboard *and* a redraw clock *and* incoming data,
//! none of them starving the others.
//!
//! ## The three multiplexed sources
//!
//! 1. **Terminal events** — [`crossterm::event::EventStream`], an async
//!    [`Stream`](futures::Stream) of terminal events. It exists only under
//!    crossterm's `event-stream` cargo feature (enabled in the workspace
//!    `Cargo.toml`). `EventStream` is a crossterm-*native* async type, so it is
//!    the **one** type we import from the direct `crossterm` dependency (same
//!    pinned 0.28 the workspace already declares). The [`Event`]/[`KeyCode`]/…
//!    values it yields are matched using the types re-exported through
//!    `ratatui::crossterm::event` (exactly as ex08 does) — byte-identical to what
//!    the stream produces. `StreamExt::next()` yields
//!    `Option<std::io::Result<Event>>`, so we handle three cases: a real event,
//!    a transient read error (ignored gracefully), and end-of-stream (quit).
//! 2. **A UI tick** — [`tokio::time::interval`] firing every [`TICK`]. It drives
//!    time-based state (the uptime readout) and guarantees a redraw cadence even
//!    when nothing else happens, the async analogue of ex08's poll-timeout tick.
//! 3. **A background data channel** — a [`tokio::sync::mpsc`] receiver fed by a
//!    **producer task** that samples host metrics on *its own* cadence and sends
//!    snapshots to the UI. This **decouples acquisition from rendering**: the
//!    producer can sample slowly (or block) without ever stalling the redraw.
//!
//! ## Everything still maps to one `Action`
//!
//! Each `select!` arm computes an `Option<Action>` and funnels it into the same
//! [`App::update`]: a keystroke becomes [`Action::Quit`] or [`Action::Key`], a
//! tick becomes [`Action::Tick`], a telemetry snapshot becomes
//! [`Action::Metrics`]. The producer task pushes a *data message* — the same
//! mechanism a timer or a test uses — proving the architecture does not care
//! *where* an action comes from.
//!
//! ## Blocking work and `spawn_blocking`
//!
//! Async only helps if nothing on a runtime worker thread *blocks*. For
//! genuinely blocking work — a slow IPC read, a hardware/EtherCAT cycle, a
//! synchronous socket — the right tool is [`tokio::task::spawn_blocking`] (or a
//! dedicated OS thread), which moves the blocking call off the async worker pool
//! so the UI's futures keep making progress. Here the producer samples
//! [`sysinfo`], whose refresh is sub-millisecond, so calling it directly in an
//! async task is fine. But the final monitor's IPC source is *exactly* where
//! `spawn_blocking` earns its keep: wrap the blocking read there, send the result
//! down the same mpsc channel, and the UI loop below does not change at all.
//!
//! ## Runtime flavor: `multi_thread`
//!
//! `main` uses `#[tokio::main(flavor = "multi_thread")]`. A multi-thread runtime
//! schedules tasks across several worker threads, so a producer task that *does*
//! block (the eventual IPC source) cannot stall the thread running the UI render
//! — they live on different workers. The alternative,
//! `flavor = "current_thread"`, runs everything on one thread; it is lighter and
//! perfectly fine for purely cooperative tasks, but a single blocking call there
//! would freeze the whole UI. Because this lesson is the bridge to a
//! real-time-adjacent monitor whose data source may block, `multi_thread` is the
//! honest default to teach.
//!
//! ## Render cadence
//!
//! The loop renders **after every handled action**. Since the tick fires on a
//! fixed [`TICK`] cadence and always produces [`Action::Tick`], the UI stays live
//! (uptime advances, held metrics keep showing) even with no keyboard or data
//! activity — without busy-spinning, because `select!` parks until something is
//! actually ready.
//!
//! ## Observability (the repo teaching principle)
//!
//! Multiplexing is made *visible*: three independent counters (`key events`,
//! `ticks`, `data msgs`) climb at their own rates, and a bounded scrolling log of
//! recent actions shows `Key`/`Tick`/`Metrics` interleaving in real time. Two
//! gauges show the live CPU% / Mem% the producer sampled off the UI thread.
//!
//! ## Why there is no logging
//!
//! As in ex01–ex08: no `println!` / `dbg!` / `tracing` while the alternate
//! screen is live — stdout writes land on top of the rendered frame and corrupt
//! it. Everything worth observing is drawn into the UI.
//!
//! ## Run with:
//!
//! ```text
//! just -f utils_3_tui/justfile run_ex09
//! cargo run -p ex09_async_tokio_loop
//! ```

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use anyhow::Result;
// `EventStream` is a crossterm-native async type and is the ONLY item taken from
// the direct `crossterm` dependency (gated behind its `event-stream` feature).
// It is the same pinned 0.28 the workspace declares, so the `Event` it yields is
// identical to the `Event` imported via ratatui's re-export below.
use crossterm::event::EventStream;
use futures::StreamExt;
use ratatui::Frame;
// crossterm via ratatui's re-export: guarantees the same crossterm version/types
// ratatui uses. These are the types we match on — byte-identical to what
// `EventStream` yields.
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Gauge, Paragraph};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};
use tokio::sync::mpsc;

use shared::terminal;

/// How often the **UI tick** fires ([`tokio::time::interval`]). ~250 ms keeps the
/// uptime readout advancing smoothly and guarantees a redraw cadence even when no
/// key or data event arrives. Unlike ex08's poll timeout, this is a real timer
/// awaited inside [`tokio::select!`], so it never busy-spins.
const TICK: Duration = Duration::from_millis(250);

/// Preferred cadence of the background **producer** task. The effective interval
/// is the larger of this and [`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`] (see
/// [`producer_interval`]), because `sysinfo`'s CPU usage is a diff between two
/// refreshes that must be at least that minimum apart.
const PRODUCER_MIN: Duration = Duration::from_millis(500);

/// Bound on the recent-actions log buffer. Old entries are dropped from the front
/// once this many are held, so the [`VecDeque`] can never grow without limit.
const LOG_CAP: usize = 10;

/// Capacity of the producer→UI [`mpsc`] channel. A small buffer absorbs brief
/// bursts; if the UI ever fell far behind, `send().await` would back-pressure the
/// producer rather than grow unbounded.
const CHANNEL_CAP: usize = 16;

/// Resolve the producer's refresh interval: the larger of [`PRODUCER_MIN`] and
/// [`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`].
///
/// The CPU-usage diff is only valid when two refreshes are at least the crate's
/// minimum apart; taking the max guarantees we never sample faster than that
/// floor on any platform. A plain `fn` (not `const fn`) because [`Duration::max`]
/// is not `const` on the pinned toolchain — mirrors ex06's `refresh_interval`.
fn producer_interval() -> Duration {
    PRODUCER_MIN.max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL)
}

/// A single sampled snapshot of host metrics, produced off the UI thread and sent
/// over the channel as an [`Action::Metrics`] payload. Both fields are already
/// clamped to `[0, 100]` by the producer, so the view can cast them without
/// re-checking. Holding `f64`s is why [`Action`] cannot be `Copy`/`Eq`.
#[derive(Clone, PartialEq, Debug)]
struct MetricsSnapshot {
    /// Global CPU usage, clamped to `[0, 100]`.
    cpu_percent: f64,
    /// Memory used as a percentage of total, clamped to `[0, 100]`.
    mem_percent: f64,
}

/// **The vocabulary of change** (ex08's idea, extended for async). Every variant
/// names one thing that can happen; [`App::update`] has exactly one arm per
/// variant. The key extension over ex08 is [`Action::Metrics`], a *data message*
/// carrying a payload from a background task — proof that the architecture treats
/// async input identically to a keystroke.
///
/// Because [`MetricsSnapshot`] holds `f64`s, this enum derives only
/// `Clone, PartialEq, Debug` (no `Copy`/`Eq`, unlike ex08's all-unit enum).
#[derive(Clone, PartialEq, Debug)]
enum Action {
    /// Tear down and exit (sets [`App::should_quit`]). From `q`/`Esc`/`Ctrl-C`,
    /// or end-of-stream on the terminal-event source.
    Quit,
    /// A UI tick from the [`tokio::time::interval`]. Advances the uptime readout
    /// (derived at render time) and bumps the `ticks` counter so the timer source
    /// is visibly distinct from the others.
    Tick,
    /// A non-quit key press. Bumps the `key events` counter so any keystroke is
    /// observable, without each key needing its own variant — this lesson is about
    /// the async multiplexing, not a rich keymap.
    Key,
    /// A telemetry snapshot pushed by the background producer task. Stored into
    /// the app and counted in `data msgs`.
    Metrics(MetricsSnapshot),
}

/// **The entire application state, in one place** (ex08's rule). The loop owns
/// only this `App`, the terminal, and the stream/channel; every counter, the
/// latest metrics, the log, and the quit flag are fields here. Because all state
/// is in one struct and [`App::update`] is the only mutator, the app is driven by
/// actions in tests with no terminal and no tokio runtime.
struct App {
    /// `true` once the user (or end-of-stream) asks to quit. The loop runs until
    /// this is set, so the quit *condition* is state like everything else.
    should_quit: bool,
    /// Latest CPU usage from the producer, clamped to `[0, 100]`. Held between
    /// snapshots so the gauge shows the last real value.
    cpu_percent: f64,
    /// Latest memory usage from the producer, clamped to `[0, 100]`.
    mem_percent: f64,
    /// How many non-quit key presses have been handled (the keyboard source).
    key_events: u64,
    /// How many UI ticks have fired (the timer source).
    ticks: u64,
    /// How many telemetry snapshots have arrived (the data-channel source).
    data_msgs: u64,
    /// Bounded ring buffer of recent action descriptions, newest at the back.
    /// Capped at [`LOG_CAP`]; [`App::push_log`] pops the front when over cap, so
    /// it can never grow without bound. Makes `select!` interleaving visible.
    log: VecDeque<String>,
    /// Captured once at startup; `start.elapsed()` is the uptime in the header.
    start: Instant,
}

impl App {
    /// The initial state: not quitting, zeroed metrics and counters, an empty
    /// (pre-allocated) log, and the uptime clock started.
    fn new() -> Self {
        Self {
            should_quit: false,
            cpu_percent: 0.0,
            mem_percent: 0.0,
            key_events: 0,
            ticks: 0,
            data_msgs: 0,
            log: VecDeque::with_capacity(LOG_CAP),
            start: Instant::now(),
        }
    }

    /// **The single mutation site.** Apply one [`Action`] to the state — the only
    /// `&mut self` method that changes app state, exactly as in ex08. Every handled
    /// action also pushes a short line into the bounded log so the interleaving of
    /// the three sources is observable. All arithmetic uses
    /// [`u64::saturating_add`], so the counters never overflow or panic.
    fn update(&mut self, action: Action) {
        match action {
            Action::Quit => {
                self.should_quit = true;
                self.push_log("Quit");
            }
            Action::Tick => {
                self.ticks = self.ticks.saturating_add(1);
                self.push_log("Tick");
            }
            Action::Key => {
                self.key_events = self.key_events.saturating_add(1);
                self.push_log("Key");
            }
            Action::Metrics(snap) => {
                // Re-store the already-clamped values from the producer.
                self.cpu_percent = snap.cpu_percent;
                self.mem_percent = snap.mem_percent;
                self.data_msgs = self.data_msgs.saturating_add(1);
                self.push_log(&format!(
                    "Metrics cpu={:.0}% mem={:.0}%",
                    snap.cpu_percent, snap.mem_percent
                ));
            }
        }
    }

    /// Push one entry into the bounded action log, dropping the oldest entry first
    /// when at capacity. Bounding on *every* push is what keeps the buffer from
    /// growing without limit over a long-running session.
    fn push_log(&mut self, entry: &str) {
        if self.log.len() >= LOG_CAP {
            self.log.pop_front();
        }
        self.log.push_back(entry.to_string());
    }
}

/// **Pure event → action mapping** (ex08's rule). Translate a raw crossterm
/// [`Event`] into the [`Action`] it means, or `None` for events the app ignores.
/// Takes `&App` (never `&mut`) — it reads, it does not mutate. Only
/// [`KeyEventKind::Press`] events count, so a key *release* on terminals that
/// report them doesn't double-fire.
///
/// `q`/`Esc`/`Ctrl-C` → [`Action::Quit`]; any other press → [`Action::Key`]
/// (so `key_events` visibly climbs); non-key / non-press events → `None`.
///
/// The `_app` parameter is unused here (this lesson has no per-context key
/// meaning), but the signature mirrors ex08 so the mapping stays the obvious place
/// to grow a contextual keymap later.
fn event_to_action(_app: &App, event: Event) -> Option<Action> {
    let Event::Key(key) = event else {
        // Non-key events (resize, focus, paste, …) need no action: the loop
        // redraws on the next tick regardless.
        return None;
    };
    if key.kind != KeyEventKind::Press {
        return None;
    }
    if is_quit(key) {
        return Some(Action::Quit);
    }
    // Any other press is an observable key event.
    Some(Action::Key)
}

/// Decide whether a key event means "quit": `q`, `Esc`, or `Ctrl-C`. The caller
/// has already gated on [`KeyEventKind::Press`], so we only inspect the code and
/// modifiers here. Identical to ex08's helper.
fn is_quit(key: KeyEvent) -> bool {
    matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
        || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

/// Spawn the background **producer** task and return the receiving half of the
/// channel it sends on.
///
/// The task owns a minimal [`System`] (CPU usage + RAM only), loops on its own
/// [`tokio::time::interval`] at [`producer_interval`], and on each tick refreshes,
/// computes clamped CPU% / Mem%, and sends a [`MetricsSnapshot`]. Two design
/// points carried over from ex06:
///
/// * **First-reading discard.** `sysinfo`'s CPU usage is a diff between two
///   refreshes, so the reading right after the priming refresh is meaningless.
///   The `primed` flag skips sending until the *second* refresh, so the UI never
///   sees that garbage value.
/// * **Clean shutdown.** When the UI quits it drops the receiver; the next
///   `tx.send(..).await` then returns `Err`, and the task `break`s out of its
///   loop and ends — no orphaned task, no panic.
///
/// `spawn_blocking` note: `sysinfo`'s refresh is sub-millisecond, so sampling
/// directly in this async task is fine. If this were a *blocking* source (a slow
/// IPC read, an EtherCAT cycle), the blocking call would go inside
/// [`tokio::task::spawn_blocking`] (or a dedicated thread) and the result would be
/// sent down this same channel — the UI loop would not change.
fn spawn_producer() -> mpsc::Receiver<MetricsSnapshot> {
    let (tx, rx) = mpsc::channel::<MetricsSnapshot>(CHANNEL_CAP);

    tokio::spawn(async move {
        // Build the minimal System (CPU usage + RAM) and take the priming refresh
        // that establishes the first half of the CPU diff.
        let refresh_kind = RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing().with_cpu_usage())
            .with_memory(MemoryRefreshKind::nothing().with_ram());
        let mut system = System::new_with_specifics(refresh_kind);
        system.refresh_specifics(refresh_kind);

        let mut interval = tokio::time::interval(producer_interval());
        // The first interval tick fires immediately; combined with `primed` this
        // simply consumes the meaningless post-construction reading.
        let mut primed = false;

        loop {
            interval.tick().await;

            system.refresh_specifics(refresh_kind);

            // First valid reading after construction is the throwaway CPU diff.
            if !primed {
                primed = true;
                continue;
            }

            // Clamp before any downstream cast so the gauge's `percent <= 100`
            // assert always holds.
            let cpu_percent = f64::from(system.global_cpu_usage()).clamp(0.0, 100.0);

            // Memory: total_memory()/used_memory() are BYTES in sysinfo 0.39.
            let total = system.total_memory();
            let used = system.used_memory();
            let mem_percent = if total == 0 {
                0.0
            } else {
                (used as f64 / total as f64 * 100.0).clamp(0.0, 100.0)
            };

            let snapshot = MetricsSnapshot {
                cpu_percent,
                mem_percent,
            };

            // If the UI has dropped the receiver (quit), the send fails — break
            // cleanly so the task ends instead of looping forever.
            if tx.send(snapshot).await.is_err() {
                break;
            }
        }
    });

    rx
}

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<()> {
    // Keyboard-only lesson, so plain `init` (no mouse capture). The panic hook
    // installed inside `init` still restores the terminal on an unwind. This SYNC
    // setup runs fine before we enter the async loop.
    let mut terminal = terminal::init()?;

    let mut app = App::new();
    let run_result = run(&mut terminal, &mut app).await;

    // Restore on the *normal* path, before returning (ex08's safety shape). We
    // capture the loop result first and restore unconditionally, so a loop error
    // never leaves the terminal wedged. The panic path is covered by the hook.
    terminal::restore()?;
    run_result
}

/// **The async event loop** — the heart of the lesson. It multiplexes three
/// sources with [`tokio::select!`], maps each ready event to an `Option<Action>`,
/// funnels it through [`App::update`], and redraws. It knows nothing about
/// counters or gauges; growing the app means more `Action` variants and `update`
/// arms, never a change here — exactly like ex08, just async.
///
/// The three arms and their action mappings:
///
/// * `term_events.next()` → terminal events. `Some(Ok(ev))` →
///   [`event_to_action`]; `Some(Err(_))` → `None` (transient read error, ignored
///   gracefully); `None` → the stream ended, so quit via [`Action::Quit`].
/// * `tick.tick()` → always [`Action::Tick`]; drives the uptime and the redraw
///   cadence.
/// * `rx.recv()` → producer telemetry. `Some(snap)` → [`Action::Metrics`];
///   `None` → the producer is gone (channel closed), which is **not** a quit
///   condition — the UI keeps running, so this maps to `None`.
///
/// After computing the action we apply it (if any) and redraw, so the UI updates
/// after every handled event — including every tick, keeping it live.
///
/// Returns `Ok(())` when the app sets `should_quit`, or an error if drawing fails.
async fn run(terminal: &mut terminal::Tui, app: &mut App) -> Result<()> {
    let mut term_events = EventStream::new();
    let mut tick = tokio::time::interval(TICK);
    let mut rx = spawn_producer();

    // Draw once up front so the UI is visible before the first event arrives.
    terminal.draw(|frame| view(app, frame))?;

    loop {
        let action = tokio::select! {
            // Source 1: terminal events (async stream).
            maybe_ev = term_events.next() => match maybe_ev {
                Some(Ok(ev)) => event_to_action(app, ev),
                // Transient read error: ignore gracefully, no action.
                Some(Err(_)) => None,
                // Stream ended (stdin closed): quit cleanly.
                None => Some(Action::Quit),
            },
            // Source 2: the UI tick timer.
            _ = tick.tick() => Some(Action::Tick),
            // Source 3: the background producer's data channel. `Some(snap)`
            // becomes an `Action::Metrics`; `None` (producer gone / channel
            // closed) maps to `None` — that is NOT a quit condition, the UI keeps
            // running. `Option::map` expresses exactly that.
            maybe_snap = rx.recv() => maybe_snap.map(Action::Metrics),
        };

        if let Some(action) = action {
            app.update(action);
        }

        terminal.draw(|frame| view(app, frame))?;

        if app.should_quit {
            break;
        }
    }

    Ok(())
}

/// **Render the whole frame FROM state.** Reads `app` to build widgets; it
/// contains no business logic and decides nothing about what the state should be.
/// Unlike ex08 it takes `&App` (not `&mut App`) because ex09 holds no
/// [`StatefulWidget`](ratatui::widgets::StatefulWidget) needing render-time `&mut`.
///
/// Canonical outer split (ex04–ex08): header [`Constraint::Length`]`(3)`, a
/// [`Constraint::Min`]`(0)` body, footer [`Constraint::Length`]`(3)`.
fn view(app: &App, frame: &mut Frame) {
    let area = frame.area();
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas(area);

    view_header(app, frame, header_area);
    view_body(app, frame, body_area);
    view_footer(frame, footer_area);
}

/// The top bar: lesson title plus the uptime readout (derived from `app.start`,
/// advanced conceptually through [`Action::Tick`]).
fn view_header(app: &App, frame: &mut Frame, area: Rect) {
    let uptime = app.start.elapsed().as_secs_f64();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(format!(
            " utils_3_tui \u{00b7} ex09 async_tokio_loop \u{00b7} uptime {uptime:6.1}s "
        ));

    frame.render_widget(block, area);
}

/// Arrange the body into the counters line, the two gauges, and the action log,
/// then render each. A nested vertical split (the ex03 technique).
fn view_body(app: &App, frame: &mut Frame, area: Rect) {
    let [counters_area, gauges_area, log_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(6),
        Constraint::Min(0),
    ])
    .areas(area);

    view_counters(app, frame, counters_area);
    view_gauges(app, frame, gauges_area);
    view_log(app, frame, log_area);
}

/// **Counters panel** — the three independent source counts side by side. Seeing
/// `key events`, `ticks`, and `data msgs` climb at *different* rates is the direct
/// visual proof that `select!` is interleaving three concurrent sources.
fn view_counters(app: &App, frame: &mut Frame, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" sources multiplexed by tokio::select! ");

    let line = Line::from(vec![
        Span::styled("key events ", Style::default().add_modifier(Modifier::DIM)),
        Span::styled(
            format!("{:<6}", app.key_events),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("ticks ", Style::default().add_modifier(Modifier::DIM)),
        Span::styled(
            format!("{:<6}", app.ticks),
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("data msgs ", Style::default().add_modifier(Modifier::DIM)),
        Span::styled(
            format!("{:<6}", app.data_msgs),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    ]);

    frame.render_widget(Paragraph::new(line).block(block), area);
}

/// **Gauges panel** — the live CPU% and Mem% the producer sampled off the UI
/// thread, stacked. Both percentages are clamped to `[0, 100]` *again* before the
/// `round() as u16` cast because [`Gauge::percent`] asserts `percent <= 100`; the
/// clamp must guarantee it even though the producer already clamped.
fn view_gauges(app: &App, frame: &mut Frame, area: Rect) {
    let [cpu_area, mem_area] =
        Layout::vertical([Constraint::Length(3), Constraint::Length(3)]).areas(area);

    let cpu = app.cpu_percent.round().clamp(0.0, 100.0) as u16;
    let cpu_gauge = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" CPU load (off-thread sample) "),
        )
        .gauge_style(
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )
        .use_unicode(true)
        .percent(cpu)
        .label(format!("{cpu:>3}%"));
    frame.render_widget(cpu_gauge, cpu_area);

    let mem = app.mem_percent.round().clamp(0.0, 100.0) as u16;
    let mem_gauge = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Memory (off-thread sample) "),
        )
        .gauge_style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )
        .use_unicode(true)
        .percent(mem)
        .label(format!("{mem:>3}%"));
    frame.render_widget(mem_gauge, mem_area);
}

/// **Action log panel** — the bounded [`App::log`] rendered newest-last, showing
/// `Key` / `Tick` / `Metrics` entries interleaving as the three sources fire.
/// Reading top-to-bottom is oldest-to-newest within the kept window.
fn view_log(app: &App, frame: &mut Frame, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" recent actions (interleaved) ");

    let lines: Vec<Line> = app
        .log
        .iter()
        .map(|entry| Line::from(Span::raw(entry.as_str())))
        .collect();

    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// The bottom bar: key hints. Static content, rendered every frame like
/// everything else — immediate mode has no "draw once".
fn view_footer(frame: &mut Frame, area: Rect) {
    let block = Block::default().borders(Borders::ALL);

    let line = Line::from(Span::styled(
        "q/Esc/Ctrl-C quit  \u{00b7}  any other key counts as a key event",
        Style::default().add_modifier(Modifier::DIM),
    ));

    frame.render_widget(Paragraph::new(line).block(block), area);
}

#[cfg(test)]
mod tests {
    //! As in ex08, these tests drive the app entirely through [`Action`]s and
    //! assert on the resulting state — no terminal, no tokio runtime, no I/O.
    //! [`App::update`] is sync and pure-state, so async multiplexing is irrelevant
    //! to testing the logic.

    use super::*;

    #[test]
    fn metrics_action_stores_values_and_counts() {
        let mut app = App::new();
        assert_eq!(app.data_msgs, 0);

        app.update(Action::Metrics(MetricsSnapshot {
            cpu_percent: 42.0,
            mem_percent: 73.0,
        }));

        assert_eq!(app.cpu_percent, 42.0);
        assert_eq!(app.mem_percent, 73.0);
        assert_eq!(app.data_msgs, 1, "a Metrics action must bump data_msgs");
    }

    #[test]
    fn quit_sets_should_quit() {
        let mut app = App::new();
        assert!(!app.should_quit);

        app.update(Action::Quit);
        assert!(app.should_quit, "Quit action must raise should_quit");
    }

    #[test]
    fn tick_bumps_ticks() {
        let mut app = App::new();
        assert_eq!(app.ticks, 0);

        app.update(Action::Tick);
        app.update(Action::Tick);
        assert_eq!(app.ticks, 2);
    }

    #[test]
    fn key_action_bumps_key_events() {
        let mut app = App::new();
        assert_eq!(app.key_events, 0);

        app.update(Action::Key);
        assert_eq!(app.key_events, 1);
    }

    #[test]
    fn log_buffer_stays_bounded() {
        let mut app = App::new();
        // Push well past the cap; the buffer must never exceed LOG_CAP.
        for _ in 0..(LOG_CAP * 5) {
            app.update(Action::Tick);
        }
        assert_eq!(app.log.len(), LOG_CAP, "log must be bounded at LOG_CAP");
    }

    #[test]
    fn quit_event_maps_to_quit_action() {
        let app = App::new();
        let q = Event::Key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        assert_eq!(event_to_action(&app, q), Some(Action::Quit));
    }

    #[test]
    fn other_key_press_maps_to_key_action() {
        let app = App::new();
        let a = Event::Key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        assert_eq!(event_to_action(&app, a), Some(Action::Key));
    }

    #[test]
    fn key_release_maps_to_nothing() {
        let app = App::new();
        let mut release = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;
        assert_eq!(
            event_to_action(&app, Event::Key(release)),
            None,
            "only Press events should map to actions"
        );
    }
}
