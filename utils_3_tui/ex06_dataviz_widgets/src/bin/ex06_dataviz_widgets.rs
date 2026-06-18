//! # ex06 — Data-visualization widgets on **real** system metrics (`sysinfo`)
//!
//! Lessons three and four built the *layout solver* and the *static* widgets;
//! lesson five made widgets *stateful* and introduced a deterministic,
//! time-driven dummy animator. This lesson is the **core visualization lesson**
//! for the robot-monitor dashboard we are building toward: it puts ratatui's
//! five data-viz widgets on screen *all at once* — and, unlike ex05, it feeds
//! every one of them **genuinely live data** read from the host machine via the
//! [`sysinfo`] crate. Nothing on screen is faked anymore.
//!
//! Per this repo's teaching principle, the screen itself has to *demonstrate*
//! the concept — and here it does so with real telemetry: open another program,
//! load a core, copy a big file over the network, and the gauges, bars, and
//! traces all move in response.
//!
//! ## The five widgets, the real metric each shows, and its monitor panel
//!
//! Every widget here is a stand-in for a panel of the eventual real-time
//! robot-monitor dashboard, now driven by a real host metric:
//!
//! | Widget        | Real metric (this demo)        | Future monitor panel       |
//! | ------------- | ------------------------------ | -------------------------- |
//! | [`Gauge`]     | global CPU usage %             | CPU-load % gauge           |
//! | [`LineGauge`] | memory used / total %          | memory-usage % bar         |
//! | [`Sparkline`] | network throughput (B/s)       | network-throughput history |
//! | [`Chart`]     | CPU % + Memory % trend         | a sensor-signal scope      |
//! | [`BarChart`]  | per-logical-core usage %       | per-core load bars         |
//!
//! ## Where the data comes from: `sysinfo` 0.39
//!
//! All four "instant" panels (CPU, Memory, Per-core, Network) read **real**
//! values; this is verified on macOS / Apple Silicon (the crate is
//! cross-platform, so the same code path serves Linux and Windows too). The
//! [`Chart`] is repurposed from ex05's synthetic sensor sines into a **trend
//! view** that plots the real CPU % and Memory % over a sliding time window.
//!
//! A few `sysinfo` facts that shape the design — verified against the crate's
//! own docs for the pinned 0.39 release:
//!
//! * **CPU usage is a diff.** [`System::global_cpu_usage`] and each
//!   [`Cpu::cpu_usage`] are computed from the *difference* between two refreshes,
//!   so the **first** reading right after construction is meaningless and is
//!   **discarded**. Two refreshes must be at least
//!   [`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`] apart, which is why metric refreshes
//!   are throttled to [`REFRESH_INTERVAL`] (chosen `≥` that minimum).
//! * **Memory is in BYTES** (not KiB): [`System::total_memory`] /
//!   [`System::used_memory`]; the percentage is `used / total * 100`.
//! * **Network rate is computed from byte deltas.** We read each interface's
//!   cumulative [`NetworkData::total_received`] + [`NetworkData::total_transmitted`],
//!   sum across interfaces, and divide the *increase* since the previous refresh
//!   by the *actual* elapsed seconds to get a bytes-per-second rate. (The crate
//!   also exposes `received()`/`transmitted()` as "bytes since last refresh", but
//!   tracking the cumulative total against our own baseline gives us clean
//!   control over the pause/resume case below.)
//!
//! To keep the cost minimal we refresh only what each panel needs — CPU usage +
//! RAM on the [`System`] (via a [`RefreshKind`] built with
//! [`CpuRefreshKind::with_cpu_usage`] and [`MemoryRefreshKind::with_ram`]), and
//! the [`Networks`] list separately — rather than [`System::refresh_all`].
//!
//! ## Why sampling on the UI thread is fine (for now)
//!
//! This crate's broader focus is real-time robot control, where blocking a
//! control loop is unacceptable. Here it is acceptable: a throttled `sysinfo`
//! refresh is sub-millisecond, the monitor is **not** a hard-real-time loop, and
//! the refresh is gated to [`REFRESH_INTERVAL`] (not every UI tick). When real
//! IPC telemetry arrives in ex09 we move sampling **off** the UI thread — an
//! async task or `spawn_blocking` — so a slow source can never stall the redraw.
//!
//! ## Refresh cadence vs. UI tick
//!
//! Two clocks run at different rates, on purpose:
//!
//! * The **UI** redraws every [`TICK`] (~80 ms) so resizes and the pause toggle
//!   feel instant. [`event::poll`] gates [`event::read`], so an idle UI never
//!   busy-spins.
//! * The **metrics** refresh only every [`REFRESH_INTERVAL`] (`≥`
//!   [`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`]), tracked with an [`Instant`].
//!   Between refreshes the gauges simply hold their last real value.
//!
//! ## How the bounded buffers stay bounded
//!
//! Two histories accumulate over time, and both are **capped**:
//!
//! * The [`Sparkline`] history is a [`VecDeque`]`<u64>` of recent network rates,
//!   capped at [`NET_HISTORY`]: each refresh pushes one rate and
//!   [`VecDeque::pop_front`]s the oldest once full.
//! * The [`Chart`] keeps two [`VecDeque`]s of `(t_seconds, percent)` points over
//!   a sliding [`CHART_WINDOW`]-second window — one for CPU %, one for Memory %.
//!   Points older than the window are dropped each refresh and the length is
//!   hard-capped at [`CHART_HISTORY`].
//!
//! Neither can grow without bound, and every index/number computation is
//! panic-free: percentages are `clamp`ed *before* any cast (the [`Gauge`] asserts
//! its percent is `≤ 100`), the buffers are guarded against emptiness before any
//! min/max, the sparkline auto-scale has a non-zero floor, the per-core count is
//! guarded, and we never raw-index a slice.
//!
//! ## Pause — freezing sampling to inspect a frame
//!
//! Press `p` (or `Space`) to **pause**. Pausing stops refreshing `sysinfo` and
//! stops pushing history, so the whole display holds a static frame and a
//! `PAUSED` indicator appears in the header. Resuming continues cleanly: we do
//! **not** backfill the gap, but we **reset the network baseline** (previous
//! cumulative byte total and the previous-refresh [`Instant`]) at the moment we
//! resume, so the first post-resume rate is measured over a normal interval
//! instead of spiking from the entire pause duration. `c` clears both history
//! buffers.
//!
//! ## State and structure
//!
//! State is a single loop-local [`Metrics`] struct (it owns the [`System`], the
//! [`Networks`], the two history ring buffers, and the [`Clock`]). This is
//! intentionally **not** the App / state-vs-render split that ex08 introduces —
//! just enough scratch space so `render` is a pure function of it.
//!
//! ## Why there is no logging
//!
//! As in ex01–ex05: no `println!` / `dbg!` / `tracing` while the alternate screen
//! is live. Anything written to stdout lands *on top of* the rendered frame and
//! corrupts it. Everything worth observing — the values, the pause state — is
//! drawn into the UI instead.
//!
//! GPU load and real robot joint/sensor signals (platform-specific, and arriving
//! over IPC) are introduced in later lessons (ex09 / ex10); this lesson covers
//! the host CPU/memory/network metrics `sysinfo` exposes portably.
//!
//! ## Run with:
//!
//! ```text
//! just -f utils_3_tui/justfile run_ex06
//! cargo run -p ex06_dataviz_widgets
//! ```
//!
//! Keys: `p` / `Space` toggle pause (freeze sampling to inspect a frame);
//! `c` clears the history buffers. Press `q`, `Esc`, or `Ctrl-C` to quit.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use anyhow::Result;
use ratatui::Frame;
// crossterm via ratatui's re-export: guarantees the same crossterm version/types ratatui uses.
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::{self, Marker};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Axis, BarChart, Block, Borders, Chart, Dataset, Gauge, GraphType, LineGauge, Paragraph,
    Sparkline,
};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, Networks, RefreshKind, System};

use shared::terminal;

/// How long [`event::poll`] waits for input before giving up and letting the
/// loop redraw. This is the **UI** refresh rate: ~80 ms is smooth without
/// busy-spinning, and [`event::poll`] still gates [`event::read`] so an idle UI
/// never spins the CPU. It is *independent* of [`REFRESH_INTERVAL`] — between
/// metric refreshes the loop keeps redrawing the held values.
const TICK: Duration = Duration::from_millis(80);

/// How often the **metrics** (CPU, memory, per-core, network) are re-read from
/// `sysinfo`. Deliberately much coarser than [`TICK`]: CPU usage is a diff
/// between two refreshes and the two must be at least
/// [`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`] apart, so we pin this to the larger
/// of 500 ms and that minimum (see [`refresh_interval`]) to guarantee the floor
/// on every platform. Refreshing `sysinfo` every UI tick would be both wasteful
/// and below the CPU-diff floor.
const REFRESH_MIN: Duration = Duration::from_millis(500);

/// Number of network-rate samples kept for the [`Sparkline`]. The ring buffer is
/// capped here; once full, each push pops the oldest sample. ~120 columns is
/// wider than most panes, so the strip always has enough history to look full.
const NET_HISTORY: usize = 120;

/// Floor for the [`Sparkline`]'s dynamic auto-scale, in bytes/sec. Real network
/// throughput swings over orders of magnitude, so we scale the strip to the
/// *current window max* each frame — but clamp that max up to at least this floor
/// so an all-zero (idle) window can't divide by zero or make a single stray byte
/// fill the whole strip. 1 KiB/s reads as "quiet" rather than "broken".
const NET_SCALE_FLOOR: u64 = 1024;

/// The sliding time window, in seconds, the [`Chart`] shows. The x-axis bounds
/// track `[t - CHART_WINDOW, t]`, so the trend scrolls left as time advances and
/// points older than the window are dropped from the history.
const CHART_WINDOW: f64 = 60.0;

/// Cap on the number of `(t, percent)` points kept per [`Chart`] series. At one
/// sample per [`REFRESH_INTERVAL`] over a [`CHART_WINDOW`]-second window that is
/// ~120 points; this cap is a generous safety bound so the buffer can never grow
/// without limit even if the cadence changes.
const CHART_HISTORY: usize = 256;

/// Resolve the metric refresh interval: the larger of [`REFRESH_MIN`] and
/// [`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`].
///
/// The CPU-usage diff is only valid when two refreshes are at least the crate's
/// minimum apart; taking the max guarantees we never refresh faster than that
/// floor regardless of platform, while still honoring our preferred ~500 ms
/// cadence wherever the floor is smaller. A `const fn` is not used because
/// [`Duration::max`] is not `const` on the pinned toolchain.
fn refresh_interval() -> Duration {
    REFRESH_MIN.max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL)
}

/// A pausable wall clock that yields monotonic "seconds since start".
///
/// The [`Chart`] plots points against real elapsed seconds, and pause must
/// *freeze* that scalar so the trend holds still while paused and resumes without
/// a time jump. We track how much wall-clock time has been spent paused and
/// subtract it out:
///
/// * `start` — captured once; the origin of real time.
/// * `frozen` — total wall-clock time already spent paused (across all pauses).
/// * `paused_at` — `Some(instant)` while paused (when this pause began); `None`
///   while running.
///
/// The effective time is `(now - start) - frozen` while running, and the value
/// captured at `paused_at` while paused — so it holds perfectly still.
struct Clock {
    /// Origin of real time, captured once at construction.
    start: Instant,
    /// Total wall-clock duration spent paused so far (across all prior pauses).
    frozen: Duration,
    /// When the current pause began, or `None` if running.
    paused_at: Option<Instant>,
}

impl Clock {
    /// Start a running clock at effective time zero.
    fn new() -> Self {
        Self {
            start: Instant::now(),
            frozen: Duration::ZERO,
            paused_at: None,
        }
    }

    /// Whether the clock is currently paused.
    fn is_paused(&self) -> bool {
        self.paused_at.is_some()
    }

    /// The effective elapsed time, in seconds — the x-coordinate the [`Chart`]
    /// plots against. While paused this returns the instant the pause began
    /// (minus accumulated freeze), so it is constant; while running it advances
    /// normally. [`Duration::saturating_sub`] keeps it panic-free even if
    /// `frozen` ever exceeds the raw elapsed time.
    fn seconds(&self) -> f64 {
        let raw = match self.paused_at {
            Some(paused_at) => paused_at.duration_since(self.start),
            None => self.start.elapsed(),
        };
        raw.saturating_sub(self.frozen).as_secs_f64()
    }

    /// Toggle pause. Pausing records the moment we stopped; resuming folds the
    /// just-elapsed pause duration into `frozen` so the effective clock continues
    /// from exactly where it froze (no jump on resume).
    fn toggle_pause(&mut self) {
        match self.paused_at.take() {
            Some(paused_at) => self.frozen += paused_at.elapsed(),
            None => self.paused_at = Some(Instant::now()),
        }
    }
}

/// A single sampled snapshot of the host metrics, held between refreshes so the
/// gauges display the last *real* value rather than blanking out on a UI tick
/// that didn't refresh.
#[derive(Clone, Default)]
struct Sample {
    /// Global CPU usage, already clamped to `[0, 100]`.
    cpu_percent: f64,
    /// Memory used as a percentage of total, clamped to `[0, 100]`.
    mem_percent: f64,
    /// Bytes of RAM in use, for the human-readable label.
    mem_used_bytes: u64,
    /// Total bytes of RAM, for the human-readable label.
    mem_total_bytes: u64,
    /// Per-logical-core usage, each clamped to `[0, 100]` and rounded to a `u64`.
    /// One entry per logical core (the full P+E count on Apple Silicon).
    core_loads: Vec<u64>,
    /// Most recent network throughput, in bytes/sec, for the panel title.
    net_rate: u64,
}

/// The loop-local state this lesson tracks.
///
/// It owns the live `sysinfo` handles ([`System`] + [`Networks`]), the two
/// bounded history buffers, the latest [`Sample`], and the throttle/pause
/// bookkeeping. This is intentionally one struct, *not* the App / render split
/// ex08 adds.
struct Metrics {
    /// The pausable clock; supplies the [`Chart`]'s x-coordinate and drives the
    /// header readout and the freeze-on-pause behavior.
    clock: Clock,

    /// Live system handle, refreshed for CPU usage + RAM only.
    system: System,
    /// Live network-interface handle, refreshed separately.
    networks: Networks,

    /// The most recent fully-sampled snapshot, displayed between refreshes.
    sample: Sample,
    /// `true` once at least one *valid* (post-discard) CPU sample exists. The
    /// first refresh after construction yields a meaningless CPU diff, so we take
    /// a throwaway refresh up front and only start trusting values afterwards.
    primed: bool,

    /// When the metrics were last refreshed, for the [`REFRESH_INTERVAL`]
    /// throttle. `None` until the first refresh.
    last_refresh: Option<Instant>,
    /// Cumulative network bytes (received + transmitted, summed over interfaces)
    /// at the previous refresh, and the [`Instant`] of that refresh — the
    /// baseline for the byte-delta rate. Reset on resume so a long pause can't
    /// produce a huge first post-resume rate.
    net_baseline: Option<(u64, Instant)>,

    /// Bounded ring buffer of recent network-rate samples (bytes/sec) for the
    /// [`Sparkline`]. Capped at [`NET_HISTORY`].
    net_history: VecDeque<u64>,
    /// Bounded ring buffer of `(t_seconds, cpu%)` points for the [`Chart`].
    cpu_history: VecDeque<(f64, f64)>,
    /// Bounded ring buffer of `(t_seconds, mem%)` points for the [`Chart`].
    mem_history: VecDeque<(f64, f64)>,
}

impl Metrics {
    /// Construct the live handles and take the mandatory throwaway CPU refresh.
    ///
    /// `sysinfo`'s CPU usage is a diff between two refreshes, so the reading
    /// immediately after construction is garbage. We build the [`System`] with
    /// only CPU-usage + RAM enabled, do one priming refresh here, and leave
    /// `primed = false` so the *next* refresh (at least
    /// [`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`] later, enforced by the throttle)
    /// is the first one we actually trust.
    fn new() -> Self {
        let refresh_kind = RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing().with_cpu_usage())
            .with_memory(MemoryRefreshKind::nothing().with_ram());
        let mut system = System::new_with_specifics(refresh_kind);
        // Priming refresh: establishes the first half of the CPU diff. Its result
        // is intentionally not read.
        system.refresh_specifics(refresh_kind);

        Self {
            clock: Clock::new(),
            system,
            networks: Networks::new_with_refreshed_list(),
            sample: Sample::default(),
            primed: false,
            last_refresh: None,
            net_baseline: None,
            net_history: VecDeque::with_capacity(NET_HISTORY),
            cpu_history: VecDeque::with_capacity(CHART_HISTORY),
            mem_history: VecDeque::with_capacity(CHART_HISTORY),
        }
    }

    /// The [`RefreshKind`] describing the minimal data we re-read each tick: CPU
    /// usage and RAM only. Rebuilt cheaply per call (it is a small bitset-like
    /// value); the [`Networks`] are refreshed separately via their own handle.
    fn refresh_kind() -> RefreshKind {
        RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing().with_cpu_usage())
            .with_memory(MemoryRefreshKind::nothing().with_ram())
    }

    /// Refresh the metrics if the throttle interval has elapsed and we are not
    /// paused. Returns immediately (a no-op) when paused or when it is not yet
    /// time, so the gauges simply hold their last real value.
    ///
    /// On a real refresh it updates the [`Sample`] (CPU %, per-core, memory %,
    /// and the network rate computed from the cumulative-byte delta over the
    /// *actual* elapsed interval) and, once `primed`, pushes one sample into each
    /// bounded history. All number math is panic-free: percentages are clamped
    /// before any cast, the elapsed divisor is guarded against zero, and the
    /// per-core list is whatever length `sysinfo` reports (possibly empty).
    fn tick(&mut self) {
        if self.clock.is_paused() {
            return;
        }

        let now = Instant::now();
        let interval = refresh_interval();
        if let Some(last) = self.last_refresh
            && now.duration_since(last) < interval
        {
            return;
        }

        // --- Refresh the minimal CPU+RAM set on the System, networks separately. ---
        self.system.refresh_specifics(Self::refresh_kind());
        self.networks.refresh(true);

        // CPU: clamp before any cast so the Gauge's `percent <= 100` assert holds.
        let cpu_percent = f64::from(self.system.global_cpu_usage()).clamp(0.0, 100.0);

        // Per-core: one entry per logical core. Empty is fine (guarded downstream).
        let core_loads: Vec<u64> = self
            .system
            .cpus()
            .iter()
            .map(|cpu| f64::from(cpu.cpu_usage()).clamp(0.0, 100.0).round() as u64)
            .collect();

        // Memory: total_memory()/used_memory() are BYTES in sysinfo 0.39.
        let mem_total_bytes = self.system.total_memory();
        let mem_used_bytes = self.system.used_memory();
        let mem_percent = if mem_total_bytes == 0 {
            0.0
        } else {
            (mem_used_bytes as f64 / mem_total_bytes as f64 * 100.0).clamp(0.0, 100.0)
        };

        // Network: sum cumulative bytes over all interfaces, then take the delta
        // since our own baseline over the *actual* elapsed seconds. Using the
        // cumulative total (not the per-refresh delta) lets us reset the baseline
        // cleanly on resume so a long pause doesn't spike the first rate.
        // `Networks` derefs to a map of interface name -> data; we only need the
        // values, so iterate them directly.
        let total_bytes: u64 = self
            .networks
            .values()
            .map(|data| {
                data.total_received()
                    .saturating_add(data.total_transmitted())
            })
            .fold(0u64, u64::saturating_add);

        let net_rate = match self.net_baseline {
            Some((prev_bytes, prev_instant)) => {
                let delta_bytes = total_bytes.saturating_sub(prev_bytes);
                let elapsed = now.duration_since(prev_instant).as_secs_f64();
                if elapsed > 0.0 {
                    (delta_bytes as f64 / elapsed).round() as u64
                } else {
                    // Degenerate interval (clock didn't advance): hold last rate.
                    self.sample.net_rate
                }
            }
            // No baseline yet (first ever refresh): no rate to report.
            None => 0,
        };
        self.net_baseline = Some((total_bytes, now));

        self.last_refresh = Some(now);

        // The first post-construction refresh is the meaningless CPU diff: record
        // the snapshot for display continuity but do not start trusting/plotting
        // until the next one.
        if !self.primed {
            self.primed = true;
            self.sample = Sample {
                cpu_percent,
                mem_percent,
                mem_used_bytes,
                mem_total_bytes,
                core_loads,
                net_rate: 0,
            };
            return;
        }

        self.sample = Sample {
            cpu_percent,
            mem_percent,
            mem_used_bytes,
            mem_total_bytes,
            core_loads,
            net_rate,
        };

        // --- Push into the bounded histories. ---
        let t = self.clock.seconds();

        if self.net_history.len() >= NET_HISTORY {
            self.net_history.pop_front();
        }
        self.net_history.push_back(net_rate);

        self.cpu_history.push_back((t, cpu_percent));
        self.mem_history.push_back((t, mem_percent));
        let cutoff = t - CHART_WINDOW;
        prune_window(&mut self.cpu_history, cutoff);
        prune_window(&mut self.mem_history, cutoff);
    }

    /// Toggle pause. On *resume* we clear the network baseline so the next
    /// refresh re-establishes it over a normal interval — otherwise the elapsed
    /// time would span the whole pause and the first post-resume rate would spike.
    fn toggle_pause(&mut self) {
        let was_paused = self.clock.is_paused();
        self.clock.toggle_pause();
        // Resuming (was paused, now running): drop the stale baseline so the next
        // tick measures the rate over a fresh interval, not the pause duration.
        if was_paused {
            self.net_baseline = None;
        }
    }

    /// Clear both kinds of history buffer (the `c` key). The clock, the live
    /// handles, and the latest [`Sample`] are left untouched, so the strips
    /// simply start refilling from the current time.
    fn clear_history(&mut self) {
        self.net_history.clear();
        self.cpu_history.clear();
        self.mem_history.clear();
    }
}

/// Drop points older than `cutoff` from the front of a `(time, value)` history,
/// then enforce the [`CHART_HISTORY`] hard cap as a backstop. Both bounds work
/// from the front (oldest end), so the newest points are always retained.
fn prune_window(history: &mut VecDeque<(f64, f64)>, cutoff: f64) {
    while history.front().is_some_and(|&(x, _)| x < cutoff) {
        history.pop_front();
    }
    while history.len() > CHART_HISTORY {
        history.pop_front();
    }
}

/// Format a bytes-per-second rate into a compact human-readable string
/// (`B/s`, `KiB/s`, `MiB/s`, `GiB/s`). Binary (1024-based) units, matching how
/// `sysinfo` reports memory. Saturates at GiB/s, which is far beyond any
/// realistic interface for this lesson.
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

/// Format a byte count as gibibytes for the memory label.
fn format_gib(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    format!("{:.1} GiB", bytes as f64 / GIB)
}

fn main() -> Result<()> {
    // Keyboard-only lesson, so plain `init` (no mouse capture). The panic hook
    // installed inside `init` still restores the terminal on an unwind.
    let mut terminal = terminal::init()?;

    let mut metrics = Metrics::new();
    let run_result = run(&mut terminal, &mut metrics);

    // Restore on the *normal* path, before returning. The panic path is covered
    // separately by the hook in `init`. We capture the loop result first and
    // restore unconditionally, so a loop error never leaves the terminal wedged.
    terminal::restore()?;
    run_result
}

/// The draw/event loop, factored out so `main` can guarantee `restore()` runs
/// after it regardless of how the loop returns.
///
/// Each iteration first asks [`Metrics::tick`] to refresh the metrics *if* the
/// throttle has elapsed (and we are not paused), then redraws the whole frame
/// from the held [`Sample`] + histories, then waits up to [`TICK`] for input.
/// `p`/`Space` toggle pause, `c` clears the histories; a poll timeout simply
/// loops and redraws — which keeps the held values on screen and a resize
/// reflected promptly. `poll` gating `read` is what keeps this from busy-spinning.
///
/// Returns `Ok(())` when the user asks to quit (`q`, `Esc`, or `Ctrl-C`), or an
/// error if drawing or reading input fails.
fn run(terminal: &mut terminal::Tui, metrics: &mut Metrics) -> Result<()> {
    loop {
        // Refresh metrics if it is time (no-op while paused / between intervals),
        // then draw from the held snapshot.
        metrics.tick();
        terminal.draw(|frame| render(frame, metrics))?;

        // Block up to TICK for input. A `false` here is a timeout tick: nothing
        // arrived, but we loop and redraw anyway so a resize is picked up and the
        // metric throttle gets re-checked promptly.
        if !event::poll(TICK)? {
            continue;
        }

        if let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            if is_quit(key) {
                return Ok(());
            }
            handle_key(metrics, key);
        }
    }
}

/// Apply a (already press-gated, non-quit) key to the state.
///
/// `p` and `Space` toggle pause; `c` clears the history buffers. Unknown keys
/// are ignored.
fn handle_key(metrics: &mut Metrics, key: KeyEvent) {
    match key.code {
        KeyCode::Char('p') | KeyCode::Char(' ') => metrics.toggle_pause(),
        KeyCode::Char('c') => metrics.clear_history(),
        _ => {}
    }
}

/// Decide whether a key event means "quit": `q`, `Esc`, or `Ctrl-C`.
///
/// The caller has already gated on [`KeyEventKind::Press`], so we only inspect
/// the code and modifiers here.
fn is_quit(key: KeyEvent) -> bool {
    matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
        || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

/// Render one frame.
///
/// Reuses the canonical outer split from ex03–ex05: a header
/// ([`Constraint::Length`]`(3)`), a [`Constraint::Min`]`(0)` body, and a
/// key-hint footer ([`Constraint::Length`]`(3)`). The body is then arranged into
/// the five viz regions by *nested* layouts (see [`render_body`]).
fn render(frame: &mut Frame, metrics: &Metrics) {
    let area = frame.area();
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas(area);

    render_header(frame, header_area, metrics);
    render_body(frame, body_area, metrics);
    render_footer(frame, footer_area);
}

/// The top bar: the lesson title, the elapsed clock, and a `PAUSED`/`LIVE`
/// indicator. The clock makes it obvious sampling stops the moment you pause.
fn render_header(frame: &mut Frame, area: Rect, metrics: &Metrics) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" utils_3_tui \u{00b7} ex06 dataviz_widgets (live sysinfo) ");

    let t = metrics.clock.seconds();
    let mut spans = vec![
        Span::styled("clock ", Style::default().add_modifier(Modifier::DIM)),
        Span::styled(
            format!("{t:6.1}s"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
    ];
    if metrics.clock.is_paused() {
        spans.push(Span::styled(
            "   \u{23f8} PAUSED",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    } else {
        spans.push(Span::styled(
            "   \u{25cf} LIVE",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
}

/// Arrange the body into the five viz panels with *nested* layouts (the ex03
/// technique), then render each widget.
///
/// Vertical split into three bands:
/// * **top** (`Length(9)`) — split horizontally into Gauge | LineGauge | BarChart;
/// * **middle** (`Length(6)`) — the full-width Sparkline (short);
/// * **bottom** (`Min(0)`) — the full-width Chart, which soaks up the remaining
///   height so its axes and labels have room to be legible.
fn render_body(frame: &mut Frame, area: Rect, metrics: &Metrics) {
    let [top, middle, bottom] = Layout::vertical([
        Constraint::Length(9),
        Constraint::Length(6),
        Constraint::Min(0),
    ])
    .areas(area);

    // Top band: three side-by-side gauges/bars. The CPU gauge and memory bar are
    // narrow ratio readouts; the per-core BarChart wants the widest slot.
    let [gauge_area, line_area, bars_area] = Layout::horizontal([
        Constraint::Ratio(1, 3),
        Constraint::Ratio(1, 3),
        Constraint::Ratio(1, 3),
    ])
    .areas(top);

    render_gauge(frame, gauge_area, metrics);
    render_line_gauge(frame, line_area, metrics);
    render_barchart(frame, bars_area, metrics);
    render_sparkline(frame, middle, metrics);
    render_chart(frame, bottom, metrics);
}

/// **Gauge → CPU-load % panel (real global CPU usage).**
///
/// A filled horizontal bar fed [`Gauge::percent`] with the real
/// [`System::global_cpu_usage`]. The value is clamped to `[0, 100]` at sample
/// time *and* re-clamped here before the `round() as u16` cast, because
/// [`Gauge::percent`] asserts `percent <= 100` — the clamp must guarantee it. We
/// keep the **current** (non-deprecated) [`Gauge::gauge_style`] setter and
/// [`Gauge::use_unicode`] so the fill edge animates in fractional-cell steps.
fn render_gauge(frame: &mut Frame, area: Rect, metrics: &Metrics) {
    let cpu = metrics.sample.cpu_percent;
    // Re-clamp before the cast: the Gauge asserts percent <= 100.
    let percent = cpu.round().clamp(0.0, 100.0) as u16;

    let gauge = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" CPU load (Gauge) "),
        )
        .gauge_style(
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )
        .use_unicode(true)
        .percent(percent)
        .label(format!("{percent:>3}%"));

    frame.render_widget(gauge, area);
}

/// **LineGauge → memory-usage % panel (real used / total).**
///
/// A single-row ratio bar. The styling split is the API gotcha: the old
/// `gauge_style` is **deprecated**, so we use the current
/// [`LineGauge::filled_style`] / [`LineGauge::unfilled_style`] pair plus a
/// [`symbols::line::THICK`] line set. [`LineGauge::ratio`] takes `0.0..=1.0`, so
/// we divide the percentage by 100 (and clamp, defensively). The title carries
/// the percentage and the used/total figures in human units (GiB).
fn render_line_gauge(frame: &mut Frame, area: Rect, metrics: &Metrics) {
    let mem = metrics.sample.mem_percent;
    let ratio = (mem / 100.0).clamp(0.0, 1.0);

    let title = format!(
        " Memory {:>3.0}%  {} / {} (LineGauge) ",
        mem,
        format_gib(metrics.sample.mem_used_bytes),
        format_gib(metrics.sample.mem_total_bytes),
    );

    let line_gauge = LineGauge::default()
        .block(Block::default().borders(Borders::ALL).title(title))
        .line_set(symbols::line::THICK)
        .filled_style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )
        .unfilled_style(Style::default().fg(Color::DarkGray))
        .ratio(ratio)
        .label(format!("{mem:>3.0}%"));

    frame.render_widget(line_gauge, area);
}

/// **BarChart → per-core load panel (real per-logical-core usage).**
///
/// One vertical bar per *real* logical core (`cpus().len()` — the full P+E count
/// on Apple Silicon). We build the `(label, value)` pairs from the held
/// [`Sample::core_loads`] and hand them to [`BarChart::data`] as a `&[(&str, u64)]`.
/// Labels (`c0`..`cN`) are owned `String`s kept alive in a `Vec` and borrowed into
/// the tuple slice. [`BarChart::max`] pins the full-bar value to 100 so every bar
/// reads as 0–100% on a steady scale.
///
/// Guards: if there are zero cores (no sample yet) we render an empty bar group
/// rather than panicking, and `bar_width`/`bar_gap` are sized for a typical core
/// count — a very high count simply clips, which is acceptable for the lesson.
fn render_barchart(frame: &mut Frame, area: Rect, metrics: &Metrics) {
    let core_loads = &metrics.sample.core_loads;

    // Own the labels so the borrowed `&str` in the tuple slice outlives the call.
    let labels: Vec<String> = (0..core_loads.len()).map(|i| format!("c{i}")).collect();
    let data: Vec<(&str, u64)> = labels
        .iter()
        .zip(core_loads.iter())
        .map(|(label, &load)| (label.as_str(), load))
        .collect();

    let barchart = BarChart::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Per-core load (BarChart) "),
        )
        .data(data.as_slice())
        .bar_width(3)
        .bar_gap(1)
        .max(100)
        .bar_style(Style::default().fg(Color::Magenta))
        .value_style(
            Style::default()
                .fg(Color::Black)
                .bg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        );

    frame.render_widget(barchart, area);
}

/// **Sparkline → network-throughput history panel (real bytes/sec).**
///
/// The full-width, short scrolling strip of recent network rates. [`Sparkline::data`]
/// takes a `&[u64]` slice; a [`VecDeque`] is not guaranteed contiguous and we only
/// hold a shared ref, so we copy it into a `Vec` first (cheap for ~120 `u64`s).
///
/// Because real throughput swings over orders of magnitude, the scale is
/// **dynamic**: [`Sparkline::max`] is set to the current window's max rate, raised
/// to at least [`NET_SCALE_FLOOR`] so an all-zero window can't divide by zero or
/// make one stray byte fill the strip. The latest rate is shown in the title in
/// human-readable units via [`format_rate`].
fn render_sparkline(frame: &mut Frame, area: Rect, metrics: &Metrics) {
    let samples: Vec<u64> = metrics.net_history.iter().copied().collect();

    // Dynamic auto-scale: the window max, floored so an idle window is steady.
    let scale = samples
        .iter()
        .copied()
        .max()
        .unwrap_or(0)
        .max(NET_SCALE_FLOOR);
    let latest = samples.last().copied().unwrap_or(0);

    let title = format!(" Network throughput {} (Sparkline) ", format_rate(latest));

    let sparkline = Sparkline::default()
        .block(Block::default().borders(Borders::ALL).title(title))
        .data(&samples)
        .max(scale)
        .bar_set(symbols::bar::NINE_LEVELS)
        .style(Style::default().fg(Color::Blue));

    frame.render_widget(sparkline, area);
}

/// **Chart → CPU % + Memory % trend panel (real, repurposed).**
///
/// This replaced ex05's two synthetic sensor sines: it now plots the **real**
/// CPU % and Memory % over the sliding [`CHART_WINDOW`]-second window as two
/// distinct [`Dataset`]s (each [`GraphType::Line`] with the braille [`Marker`]
/// for sub-cell smoothness). The y-axis is fixed to `[0, 100]` (both series are
/// percentages); the x-axis bounds are derived from the [`Clock`] as
/// `[t - CHART_WINDOW, t]` — **not** from the history min/max, so an empty
/// history (before the first sample, or right after a `c` clear) can never
/// produce NaN/inf bounds. Robot sensor signals return as a real scope in the
/// final monitor, fed over IPC (ex09 / ex10).
fn render_chart(frame: &mut Frame, area: Rect, metrics: &Metrics) {
    let t = metrics.clock.seconds();

    // Copy each history into a contiguous slice the `Dataset` can borrow. Empty
    // is fine — an empty dataset simply plots nothing.
    let cpu: Vec<(f64, f64)> = metrics.cpu_history.iter().copied().collect();
    let mem: Vec<(f64, f64)> = metrics.mem_history.iter().copied().collect();

    // Slide the x window with the clock (never from history), and guard against a
    // negative window at program start so the labels read sensibly.
    let x_min = (t - CHART_WINDOW).max(0.0);
    let x_max = (x_min + CHART_WINDOW).max(x_min + 1.0);

    let datasets = vec![
        Dataset::default()
            .name("CPU %")
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(Color::Green))
            .data(&cpu),
        Dataset::default()
            .name("Mem %")
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(Color::Cyan))
            .data(&mem),
    ];

    let x_axis = Axis::default()
        .title("t (s)")
        .style(Style::default().add_modifier(Modifier::DIM))
        .bounds([x_min, x_max])
        .labels([
            Span::raw(format!("{x_min:.0}")),
            Span::raw(format!("{:.0}", (x_min + x_max) / 2.0)),
            Span::raw(format!("{x_max:.0}")),
        ]);

    let y_axis = Axis::default()
        .title("%")
        .style(Style::default().add_modifier(Modifier::DIM))
        .bounds([0.0, 100.0])
        .labels([Span::raw("0"), Span::raw("50"), Span::raw("100")]);

    let chart = Chart::new(datasets)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" CPU / Memory trend \u{00b7} green=CPU cyan=Mem (Chart) "),
        )
        .x_axis(x_axis)
        .y_axis(y_axis);

    frame.render_widget(chart, area);
}

/// The bottom bar: key hints. Static content, but rendered every frame like
/// everything else — immediate mode has no "draw once" concept.
fn render_footer(frame: &mut Frame, area: Rect) {
    let block = Block::default().borders(Borders::ALL);

    let line = Line::from(Span::styled(
        "p/Space pause  \u{00b7}  c clear history  \u{00b7}  q/Esc/Ctrl-C quit",
        Style::default().add_modifier(Modifier::DIM),
    ));

    frame.render_widget(Paragraph::new(line).block(block), area);
}
