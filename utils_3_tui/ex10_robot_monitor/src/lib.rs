//! # ex10 — Robot Monitor (capstone)
//!
//! This is the capstone exercise of the `utils_3_tui` course. It is meant to
//! integrate every concept built up across ex01–ex09: terminal setup
//! ([`shared::terminal`]-style), the draw/event loop (ex02), layout (ex03), core
//! and data-viz widgets (ex04/ex06), stateful lists & tables (ex05), styling and
//! theming (ex07), the `App`/`Action`/`update`/`view` application architecture
//! (ex08), and the async `tokio::select!` event loop (ex09).
//!
//! ## Multi-pass construction
//!
//! The capstone is assembled in **passes** so each layer can be verified
//! independently:
//!
//! * **Pass 1 (shipped): the data backend.** A self-contained, tested
//!   GPU-monitoring backend ([`gpu`]) that reads live Apple-Silicon GPU
//!   utilization on macOS via IOKit, and degrades gracefully to a no-op
//!   ("null") backend on every other platform — a unit test proves the FFI
//!   actually reads real hardware counters.
//! * **Pass 2a (this pass): the TUI skeleton + the System tab.** A `src/main.rs`
//!   binary, the ex08 Elm architecture ([`app`] / [`action`]), the ported ex07
//!   theme ([`theme`]), an off-thread metrics producer ([`system`]), and the
//!   [`ui`] renderer. The **System** tab is fully wired: live CPU / per-core /
//!   memory / network panels plus a GPU panel fed by [`gpu`]. The **Robot** tab
//!   is a clean placeholder seam.
//! * **Pass 2b (this pass): the Robot tab.** A second telemetry source ([`robot`])
//!   populates the **Robot** tab: a stateful subsystem [`List`](ratatui::widgets::List)
//!   (cursor vs. active, the ex05 distinction), a [`Table`](ratatui::widgets::Table)
//!   of the active subsystem's joints with severity-colored effort, and a per-joint
//!   effort [`BarChart`](ratatui::widgets::BarChart). It was purely additive, as the
//!   seam promised: one new [`Action::RobotState`](crate::action::Action::RobotState)
//!   (plus three robot nav actions), new `App` robot fields, one new [`ui`] branch,
//!   and exactly **one** extra `select!` arm below. Unlike the `!Send` system
//!   producer, the robot source is plain `Send` data, so it is a plain
//!   [`tokio::spawn`]ed task — see [`robot`] for the simulated-source rationale and
//!   the iceoryx-IPC swap-in note.
//!
//! ## Why a backend trait?
//!
//! The dashboard should not care *how* GPU stats are obtained. [`gpu::detect`]
//! returns a `Box<dyn GpuBackend>`, so the rest of the app programs against the
//! [`gpu::GpuBackend`] trait. On macOS that box holds an IOKit-backed reader;
//! everywhere else it holds a [`gpu::NullGpu`] that simply reports
//! "unavailable". This is the same erase-the-platform pattern the teleop/bus
//! tooling uses to keep control-loop code portable.
//!
//! ## The async loop and the `!Send` backend
//!
//! [`run`] owns the terminal lifecycle and the [`tokio::select!`] loop, exactly
//! as ex09 does. The one capstone-specific wrinkle is that the GPU backend is
//! **`!Send`** (the [`gpu::GpuBackend`] trait has no `Send` supertrait, so a
//! `Box<dyn GpuBackend>` cannot be held across an `.await` inside a
//! `tokio::spawn` task). The metrics producer therefore runs on a **dedicated OS
//! thread** rather than a spawned tokio task — see [`system::spawn_system_producer`]
//! for the full rationale. The UI side is unchanged: it still `rx.recv().await`s
//! on a [`tokio::sync::mpsc`] channel.
//!
//! ## Why there is no logging
//!
//! As in ex01–ex09: no `println!` / `dbg!` / `tracing` while the alternate
//! screen is live — stdout writes land on top of the rendered frame and corrupt
//! it. Everything worth observing is drawn into the UI.

pub mod action;
pub mod app;
pub mod gpu;
pub mod robot;
pub mod system;
pub mod theme;
pub mod ui;

use std::time::Duration;

use anyhow::Result;
// `EventStream` is a crossterm-native async type and is the ONLY item taken from
// the direct `crossterm` dependency (gated behind its `event-stream` feature).
// It is the same pinned 0.28 the workspace declares, so the `Event` it yields is
// identical to the `Event` matched via ratatui's re-export inside `app`.
use crossterm::event::EventStream;
use futures::StreamExt;

use crate::action::Action;
use crate::app::{App, event_to_action};
use shared::terminal;

/// How often the **UI tick** fires ([`tokio::time::interval`]). ~250 ms keeps the
/// uptime readout advancing smoothly and guarantees a redraw cadence even when no
/// key or data event arrives. This arm is **always armed**, so if the data
/// channel ever closes the loop still wakes on the tick instead of hot-spinning.
const TICK: Duration = Duration::from_millis(250);

/// Run the capstone: own the terminal lifecycle and the async event loop.
///
/// The shape mirrors ex09's `main`/`run` split, with the restore-on-every-path
/// safety the whole course uses:
///
/// 1. Enter "TUI mode" via [`shared::terminal::init`] (installs the chaining
///    panic hook, so a panic mid-loop still restores the terminal).
/// 2. Run the [`tokio::select!`] loop in an inner helper.
/// 3. Capture the loop's result, call [`shared::terminal::restore`]
///    **unconditionally**, then return the captured result — so an error mid-loop
///    still leaves the terminal clean.
///
/// # Errors
///
/// Propagates any error from entering TUI mode, drawing a frame, or restoring the
/// terminal.
pub async fn run() -> Result<()> {
    let mut terminal = terminal::init()?;

    let mut app = App::new();
    let loop_result = run_loop(&mut terminal, &mut app).await;

    // Restore on the *normal* path before returning (ex08/ex09's safety shape).
    // The loop result is captured first and restore runs unconditionally, so a
    // loop error never leaves the terminal wedged. The panic path is covered by
    // the hook `init` installed.
    terminal::restore()?;
    loop_result
}

/// **The async event loop** — the heart of the capstone, identical in shape to
/// ex09. It multiplexes three sources with [`tokio::select!`], maps each ready
/// event to an `Option<Action>`, funnels it through [`App::update`], and redraws.
///
/// The three arms and their action mappings:
///
/// * `term_events.next()` → terminal events. `Some(Ok(ev))` →
///   [`event_to_action`]; `Some(Err(_))` → `None` (transient read error, ignored
///   gracefully); `None` → the stream ended, so quit via [`Action::Quit`].
/// * `tick.tick()` → always [`Action::Tick`]. This arm is **always armed**: it
///   guarantees a redraw cadence *and* prevents a hot-spin if the data channel
///   ever closes (a closed `rx.recv()` resolves to `None` immediately and forever,
///   so without an always-ready timer the loop would busy-loop).
/// * `sys_rx.recv()` → system producer telemetry. `Some(snap)` →
///   [`Action::SysMetrics`]; `None` → the producer is gone (channel closed), which
///   is **not** a quit condition — the UI keeps running, so this maps to `None`.
/// * `robot_rx.recv()` → robot producer telemetry (pass 2b). `Some(snap)` →
///   [`Action::RobotState`]; `None` (producer gone) → `None`, identical to the
///   system arm — a closed robot channel is never a quit, and the always-armed tick
///   guards against hot-spinning on it. This is the **only** structural change pass
///   2b makes to the loop: one additional, equally cancel-safe arm.
///
/// After computing the action we apply it (if any) and redraw, so the UI updates
/// after every handled event — including every tick, keeping it live.
async fn run_loop(terminal: &mut terminal::Tui, app: &mut App) -> Result<()> {
    let mut term_events = EventStream::new();
    let mut tick = tokio::time::interval(TICK);
    let mut sys_rx = system::spawn_system_producer();
    let mut robot_rx = robot::spawn_robot_producer();

    // Draw once up front so the UI is visible before the first event arrives.
    terminal.draw(|frame| ui::view(app, frame))?;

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
            // Source 2: the UI tick timer — always armed (see the doc comment).
            _ = tick.tick() => Some(Action::Tick),
            // Source 3: the off-thread system producer's data channel. `Some(snap)`
            // becomes an `Action::SysMetrics`; `None` (producer gone / channel
            // closed) maps to `None` — that is NOT a quit condition, the UI keeps
            // running. `Option::map` expresses exactly that.
            maybe_snap = sys_rx.recv() => maybe_snap.map(Action::SysMetrics),
            // Source 4 (pass 2b): the robot producer's data channel. Mirror of the
            // system arm — `Some(snap)` → `Action::RobotState`; `None` (producer
            // gone) → `None`, again NOT a quit. The robot producer is a plain
            // `tokio::spawn`ed task (its data is `Send`, unlike the system backend).
            maybe_robot = robot_rx.recv() => maybe_robot.map(Action::RobotState),
        };

        if let Some(action) = action {
            app.update(action);
        }

        terminal.draw(|frame| ui::view(app, frame))?;

        if app.should_quit {
            break;
        }
    }

    Ok(())
}
