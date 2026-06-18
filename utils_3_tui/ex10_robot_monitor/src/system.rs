//! Host-metrics sampling, produced **off the UI thread** and delivered over a
//! channel as [`SystemSnapshot`]s.
//!
//! ## What this samples
//!
//! Exactly the host metrics ex06/ex09 taught, now bundled into one snapshot per
//! tick: global CPU %, per-logical-core %, memory used/total (and the derived
//! percentage), a network throughput rate, and — the capstone addition — a GPU
//! sample from the [`gpu`](crate::gpu) backend.
//!
//! ## The `sysinfo` facts that shape the loop (verified for 0.39)
//!
//! * **CPU usage is a diff.** [`System::global_cpu_usage`] and each
//!   [`Cpu::cpu_usage`](sysinfo::Cpu::cpu_usage) are computed from the *difference*
//!   between two refreshes, so the **first** reading right after construction is
//!   meaningless and is **discarded** (the `primed` flag). Two refreshes must be at
//!   least [`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`] apart, which is why the cadence
//!   is the max of [`PRODUCER_MIN`] and that minimum (see [`producer_interval`]).
//! * **Memory is in BYTES** (not KiB): [`System::total_memory`] /
//!   [`System::used_memory`]; the percentage is `used / total * 100`, guarding
//!   `total == 0`.
//! * **Network rate is computed from byte deltas.** We read each interface's
//!   cumulative [`total_received`](sysinfo::NetworkData::total_received) +
//!   [`total_transmitted`](sysinfo::NetworkData::total_transmitted), sum across
//!   interfaces with [`u64::saturating_add`], and divide the *increase* since the
//!   previous refresh by the *actual* elapsed seconds (guarding `elapsed > 0`)
//!   against a stored `net_baseline: Option<(u64, Instant)>`.
//!
//! All percentages are clamped to `[0, 100]` *before* being stored so the UI can
//! cast them without re-checking ([`Gauge`](ratatui::widgets::Gauge) asserts
//! `percent <= 100`).
//!
//! ## Why a dedicated OS thread, not `tokio::spawn` (the capstone wrinkle)
//!
//! The GPU backend is **`!Send`**: [`gpu::GpuBackend`](crate::gpu::GpuBackend) has
//! no `Send` supertrait, so a `Box<dyn GpuBackend>` cannot be held across an
//! `.await` point inside a `tokio::spawn`ed task (tokio requires spawned futures to
//! be `Send` on a multi-thread runtime). Rather than contort the backend into
//! `Send`, the producer runs on a **dedicated [`std::thread`]** that *owns* the
//! `!Send` backend together with the `sysinfo` handles. It sleeps with
//! [`std::thread::sleep`] and pushes each snapshot with
//! [`mpsc::Sender::blocking_send`] — the blocking sibling of `send().await`, which
//! is exactly what a synchronous (non-async) thread must use to feed a tokio
//! channel.
//!
//! This is not a workaround so much as the *honest* shape for a real telemetry
//! source: a blocking robot/IPC/EtherCAT reader is itself synchronous and `!Send`-ish,
//! and the right place for it is a dedicated thread (or
//! [`tokio::task::spawn_blocking`]) feeding the UI over a channel — never inline on
//! an async worker. The UI side is identical to ex09: it `rx.recv().await`s in the
//! `select!` loop and does not care that the other end is a plain OS thread.
//!
//! ## Clean shutdown
//!
//! When the UI quits it drops the [`mpsc::Receiver`]; the next
//! [`blocking_send`](mpsc::Sender::blocking_send) then returns `Err`, the thread
//! `break`s out of its loop and ends — no orphaned thread, no panic.

use std::time::{Duration, Instant};

use sysinfo::{CpuRefreshKind, MemoryRefreshKind, Networks, RefreshKind, System};
use tokio::sync::mpsc;

use crate::gpu::{self, GpuSample};

/// Preferred cadence of the background producer. The effective interval is the
/// larger of this and [`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`] (see
/// [`producer_interval`]), because `sysinfo`'s CPU usage is a diff between two
/// refreshes that must be at least that minimum apart.
const PRODUCER_MIN: Duration = Duration::from_millis(500);

/// Capacity of the producer→UI [`mpsc`] channel. A small buffer absorbs brief
/// bursts; if the UI ever fell far behind, the producer's
/// [`blocking_send`](mpsc::Sender::blocking_send) would back-pressure (block) the
/// producer thread rather than let the queue grow unbounded.
const SYSTEM_CHANNEL_CAPACITY: usize = 16;

/// Resolve the producer's refresh interval: the larger of [`PRODUCER_MIN`] and
/// [`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`].
///
/// The CPU-usage diff is only valid when two refreshes are at least the crate's
/// minimum apart; taking the max guarantees we never sample faster than that floor
/// on any platform. A plain `fn` (not `const fn`) because [`Duration::max`] is not
/// `const` on the pinned toolchain — mirrors ex06/ex09.
fn producer_interval() -> Duration {
    PRODUCER_MIN.max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL)
}

/// A single sampled snapshot of host metrics, produced off the UI thread and sent
/// over the channel as an [`Action::SysMetrics`](crate::action::Action::SysMetrics)
/// payload.
///
/// All percentages are already clamped to `[0, 100]` by the producer, so the view
/// can cast them without re-checking. Holding `f64`s and a `Vec` is why
/// [`Action`](crate::action::Action) cannot be `Copy`/`Eq`.
#[derive(Clone, PartialEq, Debug)]
pub struct SystemSnapshot {
    /// Global CPU usage, clamped to `[0, 100]`.
    pub cpu_pct: f64,
    /// Per-logical-core usage, each clamped to `[0, 100]`. One entry per logical
    /// core (the full P+E count on Apple Silicon). `f32` to match `sysinfo`'s
    /// native [`Cpu::cpu_usage`](sysinfo::Cpu::cpu_usage) return type.
    pub per_core: Vec<f32>,
    /// Memory used as a percentage of total, clamped to `[0, 100]`.
    pub mem_pct: f64,
    /// Bytes of RAM in use, for the human-readable label.
    pub mem_used_bytes: u64,
    /// Total bytes of RAM, for the human-readable label.
    pub mem_total_bytes: u64,
    /// Most recent network throughput, in bytes/sec.
    pub net_rate_bytes_per_s: u64,
    /// The latest GPU sample, or `None` when no GPU backend is available (the
    /// [`NullGpu`](crate::gpu::NullGpu) path) or a momentary sample failure — the
    /// UI's "GPU not available" branch handles both identically.
    pub gpu: Option<GpuSample>,
}

/// The minimal [`RefreshKind`] the producer re-reads each tick: CPU usage and RAM
/// only. The [`Networks`] list is refreshed via its own handle.
fn refresh_kind() -> RefreshKind {
    RefreshKind::nothing()
        .with_cpu(CpuRefreshKind::nothing().with_cpu_usage())
        .with_memory(MemoryRefreshKind::nothing().with_ram())
}

/// Spawn the background **system producer** on a dedicated OS thread and return
/// the receiving half of the channel it sends on.
///
/// The thread owns the `!Send` GPU backend (`Box<dyn GpuBackend>`), the `sysinfo`
/// [`System`] and [`Networks`] handles, the network `baseline`, and the `primed`
/// flag — none of which ever cross a thread boundary again. See the module docs
/// for the full rationale on why this is a [`std::thread`] rather than a
/// `tokio::spawn`ed task.
///
/// Each loop iteration:
///
/// 1. Sleeps [`producer_interval`] via [`std::thread::sleep`].
/// 2. Refreshes the [`System`] (CPU + RAM) and [`Networks`].
/// 3. Discards the **first** post-construction CPU reading via `primed` (the
///    meaningless diff), `continue`-ing without sending.
/// 4. Computes clamped `cpu_pct` / `per_core` / `mem_pct` / memory bytes (guarding
///    `total == 0`).
/// 5. Computes the network rate from the cumulative-byte delta vs the stored
///    baseline (guarding `elapsed > 0`).
/// 6. Samples the GPU backend (`gpu.sample()` → `Option<GpuSample>`).
/// 7. Builds a [`SystemSnapshot`] and `blocking_send`s it; on `Err` (receiver
///    dropped = UI quit) it `break`s, ending the thread cleanly.
pub fn spawn_system_producer() -> mpsc::Receiver<SystemSnapshot> {
    let (tx, rx) = mpsc::channel::<SystemSnapshot>(SYSTEM_CHANNEL_CAPACITY);

    std::thread::spawn(move || {
        // Own the !Send GPU backend on this thread; it never crosses a thread
        // boundary again, so its lack of `Send` is irrelevant here.
        let mut gpu_backend = gpu::detect();

        let kind = refresh_kind();
        let mut system = System::new_with_specifics(kind);
        // Priming refresh: establishes the first half of the CPU diff. Its result
        // is intentionally not read.
        system.refresh_specifics(kind);
        let mut networks = Networks::new_with_refreshed_list();

        // `primed` discards the first (meaningless) CPU diff after construction.
        let mut primed = false;
        // Cumulative network bytes + the instant of the previous refresh, the
        // baseline for the byte-delta rate.
        let mut net_baseline: Option<(u64, Instant)> = None;
        // Held across iterations so a degenerate (zero-elapsed) interval can reuse
        // the last computed rate instead of dividing by zero.
        let mut last_net_rate: u64 = 0;

        let interval = producer_interval();

        loop {
            std::thread::sleep(interval);

            system.refresh_specifics(kind);
            networks.refresh(true);
            let now = Instant::now();

            // First valid reading after construction is the throwaway CPU diff.
            if !primed {
                primed = true;
                continue;
            }

            // CPU: clamp before any downstream cast so the Gauge's `percent <= 100`
            // assert always holds.
            let cpu_pct = f64::from(system.global_cpu_usage()).clamp(0.0, 100.0);

            // Per-core: one f32 entry per logical core, each clamped to [0, 100].
            // Empty is fine (the UI guards an empty core list).
            let per_core: Vec<f32> = system
                .cpus()
                .iter()
                .map(|cpu| cpu.cpu_usage().clamp(0.0, 100.0))
                .collect();

            // Memory: total_memory()/used_memory() are BYTES in sysinfo 0.39.
            let mem_total_bytes = system.total_memory();
            let mem_used_bytes = system.used_memory();
            let mem_pct = if mem_total_bytes == 0 {
                0.0
            } else {
                (mem_used_bytes as f64 / mem_total_bytes as f64 * 100.0).clamp(0.0, 100.0)
            };

            // Network: sum cumulative bytes over all interfaces, then take the
            // delta since our baseline over the *actual* elapsed seconds.
            let total_bytes: u64 = networks
                .values()
                .map(|data| {
                    data.total_received()
                        .saturating_add(data.total_transmitted())
                })
                .fold(0u64, u64::saturating_add);

            let net_rate_bytes_per_s = match net_baseline {
                Some((prev_bytes, prev_instant)) => {
                    let delta_bytes = total_bytes.saturating_sub(prev_bytes);
                    let elapsed = now.duration_since(prev_instant).as_secs_f64();
                    if elapsed > 0.0 {
                        (delta_bytes as f64 / elapsed).round() as u64
                    } else {
                        // Degenerate interval (clock didn't advance): hold last rate.
                        last_net_rate
                    }
                }
                // No baseline yet (first sampled refresh): no rate to report.
                None => 0,
            };
            net_baseline = Some((total_bytes, now));
            last_net_rate = net_rate_bytes_per_s;

            // GPU: the !Send backend lives on this thread, sampled synchronously.
            // `None` (Null backend or a momentary miss) flows through unchanged.
            let gpu = gpu_backend.sample();

            let snapshot = SystemSnapshot {
                cpu_pct,
                per_core,
                mem_pct,
                mem_used_bytes,
                mem_total_bytes,
                net_rate_bytes_per_s,
                gpu,
            };

            // `blocking_send` is the synchronous-thread sibling of `send().await`.
            // If the UI dropped the receiver (quit), this returns Err — break so
            // the thread ends cleanly instead of looping forever.
            if tx.blocking_send(snapshot).is_err() {
                break;
            }
        }
    });

    rx
}
