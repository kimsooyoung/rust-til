//! The capstone's [`Action`] enum — **the vocabulary of change** (ex08's idea).
//!
//! Every variant names exactly one thing that can happen to the app, and
//! [`App::update`](crate::app::App::update) has exactly one arm per variant. The
//! point ex08 made and ex09 reinforced still holds: producing an action (from a
//! key, the UI tick, or the off-thread producer) is completely *separate* from
//! applying it, so the architecture treats async telemetry identically to a
//! keystroke. Growing the app means adding a variant here and an arm in `update` —
//! the `select!` loop never changes.

use crate::robot::RobotSnapshot;
use crate::system::SystemSnapshot;

/// Everything that can change the app.
///
/// Because [`SystemSnapshot`]/[`RobotSnapshot`] hold `f64`s and `Vec`s, this enum
/// derives only `Clone, PartialEq, Debug` (no `Copy`/`Eq`, unlike ex08's all-unit
/// enum).
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    /// Tear down and exit (sets [`App::should_quit`](crate::app::App::should_quit)).
    /// From `q`/`Esc`/`Ctrl-C`, or end-of-stream on the terminal-event source.
    Quit,
    /// A UI tick from the [`tokio::time::interval`]. Advances the uptime readout
    /// (derived at render time) and guarantees a redraw cadence.
    Tick,
    /// Move to the next tab (wrapping). From `Tab` / `Right`.
    NextTab,
    /// Move to the previous tab (wrapping). From `BackTab` / `Left`.
    PrevTab,
    /// A host-metrics snapshot pushed by the off-thread system producer. Stored as
    /// the latest sample and folded into the bounded histories.
    SysMetrics(SystemSnapshot),
    /// A robot joint-telemetry snapshot pushed by the robot producer (pass 2b).
    /// Stored as the latest sample; selection/active indices are re-clamped against
    /// it so a snapshot with fewer subsystems/joints can never leave them dangling.
    RobotState(RobotSnapshot),
    /// Move the Robot tab's subsystem-list **cursor** up by one (clamped at the
    /// top). From `Up` / `k` while on [`Tab::Robot`](crate::app::Tab::Robot). Moving
    /// the cursor does *not* change which subsystem is loaded — that is `RobotActivate`.
    RobotSelectPrev,
    /// Move the Robot tab's subsystem-list **cursor** down by one (clamped at the
    /// bottom). From `Down` / `j` while on [`Tab::Robot`](crate::app::Tab::Robot).
    RobotSelectNext,
    /// **Commit** the Robot tab's cursor as the active (loaded) subsystem, re-seating
    /// the joint table. From `Enter` while on [`Tab::Robot`](crate::app::Tab::Robot).
    RobotActivate,
}
