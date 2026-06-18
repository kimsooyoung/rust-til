//! Robot joint telemetry, produced off the UI thread and delivered over a channel
//! as [`RobotSnapshot`]s — the Robot tab's data source (pass 2b).
//!
//! ## The mirror of [`system`](crate::system), but simpler
//!
//! This module is the deliberate **mirror** of the [`system`](crate::system)
//! producer: a background task computes one snapshot per tick and `send`s it to
//! the UI over a [`tokio::sync::mpsc`] channel, and [`App::update`] is the sole
//! consumer. The crucial difference is that a [`RobotSnapshot`] is **plain `Send`
//! data** — only `String`s, `f64`s, and `Vec`s — so nothing here is `!Send`. That
//! lets the robot producer be a plain [`tokio::spawn`]ed task driving a
//! [`tokio::time::interval`], which is the *simpler* of the two shapes the course
//! teaches. The system producer needed a dedicated [`std::thread`] only because its
//! GPU backend is `!Send`; with no such constraint here we take the lighter task.
//!
//! ## Simulated source — and the real swap-in
//!
//! The joint values are a **deterministic time-driven simulation**, not real
//! telemetry — exactly ex05's animator, lifted out of the render loop and onto the
//! producer. Each tick computes, per joint, from the elapsed seconds `t`:
//!
//! ```text
//! position = base + amp * sin(2π·freq·t + phase)
//! velocity = amp · 2π·freq · cos(2π·freq·t + phase)   // analytic d/dt of position
//! effort   = effort_base + effort_amp * |sin(2π·freq·t + phase)|
//! ```
//!
//! Every per-joint parameter is derived **purely from the joint's index** (no RNG),
//! so the motion is reproducible run to run yet the joints do not march in lockstep.
//! The effort envelope is tuned so a handful of joints periodically cross the
//! WARN/CRIT effort thresholds (see [`EFFORT_FULL_SCALE_NM`] and
//! [`crate::theme::Theme::WARN`]/[`CRIT`](crate::theme::Theme::CRIT)), which is what
//! makes the severity coloring in the UI **observable** rather than always green.
//!
//! In a real robot the source would be **iceoryx IPC** (or EtherCAT, or a ROS
//! bridge): a blocking read of the latest joint state off a shared-memory queue.
//! That read is synchronous and likely `!Send`, so the *real* swap-in mirrors the
//! [`system`](crate::system) producer's shape — a dedicated [`std::thread`] doing
//! the blocking read and `blocking_send`ing each frame — not this `tokio::spawn`ed
//! task. The data type ([`RobotSnapshot`]) and the channel stay identical, so only
//! the producer body changes: the UI side never knows the difference.
//!
//! ## Clean shutdown
//!
//! When the UI quits it drops the [`mpsc::Receiver`]; the next
//! [`send`](mpsc::Sender::send) then resolves to `Err`, the task `break`s out of its
//! loop and ends — no orphaned task, no panic. The always-armed UI tick in the
//! [`run_loop`](crate::run) `select!` means a closed channel never hot-spins the UI.

use std::f64::consts::TAU;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;

/// Cadence of the robot producer. ~50 ms (20 Hz) is fast enough for the joint
/// motion to read as smooth in the UI without flooding the channel; it is well
/// under the UI's ~250 ms redraw tick, so the latest snapshot is always fresh.
const PRODUCER_INTERVAL: Duration = Duration::from_millis(50);

/// Capacity of the producer→UI [`mpsc`] channel. A small buffer absorbs brief
/// bursts; if the UI fell behind, the producer's [`send`](mpsc::Sender::send) would
/// back-pressure (await) rather than let the queue grow unbounded.
const ROBOT_CHANNEL_CAPACITY: usize = 16;

/// Full-scale effort, in newton-metres, that maps to severity `100`. Effort is
/// normalized to a `[0, 100]` severity by `effort / EFFORT_FULL_SCALE_NM * 100`
/// (clamped), so the shared [`severity_style`](crate::theme::Theme::severity_style)
/// — calibrated on the WARN=60 / CRIT=85 percent thresholds — recolors joint effort
/// without a second threshold scheme.
///
/// With this scale the WARN threshold sits at `0.60 * 50 = 30 Nm` and CRIT at
/// `0.85 * 50 = 42.5 Nm`. The simulation's effort envelope is tuned (see
/// [`JointSpec::sample`]) so some joints' peak effort climbs past those, making the
/// yellow/red coloring appear and disappear as the joints swing.
pub const EFFORT_FULL_SCALE_NM: f64 = 50.0;

/// Map a raw effort in Nm to a `[0, 100]` severity scale for the theme's
/// severity coloring. Clamped so a stray large effort can never produce an
/// out-of-range value the [`Gauge`](ratatui::widgets::Gauge)/severity logic would
/// choke on.
///
/// # Examples
///
/// ```
/// use ex10_robot_monitor::robot::{effort_severity, EFFORT_FULL_SCALE_NM};
///
/// assert_eq!(effort_severity(0.0), 0.0);
/// assert_eq!(effort_severity(EFFORT_FULL_SCALE_NM), 100.0);
/// // Past full scale saturates rather than overflowing.
/// assert_eq!(effort_severity(EFFORT_FULL_SCALE_NM * 2.0), 100.0);
/// ```
#[must_use]
pub fn effort_severity(effort_nm: f64) -> f64 {
    (effort_nm / EFFORT_FULL_SCALE_NM * 100.0).clamp(0.0, 100.0)
}

/// One sampled joint reading at one instant — the plain `Send` data the Robot tab
/// renders. Produced fresh each tick by [`JointSpec::sample`].
///
/// Units: `position` in radians, `velocity` in radians/second, `effort` (torque) in
/// newton-metres.
#[derive(Clone, PartialEq, Debug)]
pub struct JointSample {
    /// Joint name, e.g. `"l_shoulder_pan"`.
    pub name: String,
    /// Joint position, in radians.
    pub position: f64,
    /// Joint velocity, in radians per second.
    pub velocity: f64,
    /// Joint effort (torque), in newton-metres. Mapped to severity via
    /// [`effort_severity`] for the UI's coloring.
    pub effort: f64,
}

/// One robot subsystem in a snapshot: a labelled group of sampled joints. Joint
/// counts deliberately vary between subsystems so switching the active one visibly
/// changes the joint table's length (and exercises the re-seat clamp).
#[derive(Clone, PartialEq, Debug)]
pub struct Subsystem {
    /// Display name shown in the left list, e.g. `"Left Arm"`.
    pub name: String,
    /// The sampled joints belonging to this subsystem at this instant.
    pub joints: Vec<JointSample>,
}

/// A full snapshot of every subsystem's joints at one instant — the payload of
/// [`Action::RobotState`](crate::action::Action::RobotState).
///
/// This is **plain `Send` data** (`String`/`f64`/`Vec` only); it crosses an mpsc
/// channel and is held across `.await`, so it must never gain a `!Send` field.
#[derive(Clone, PartialEq, Debug)]
pub struct RobotSnapshot {
    /// Every subsystem, in a fixed order, each with its joints sampled at the same
    /// instant. May be empty in principle; the UI guards that.
    pub subsystems: Vec<Subsystem>,
}

/// The static *shape* of one joint's synthesized signal — never sent over the
/// channel. Lives only on the producer; each tick it is [`sample`](JointSpec::sample)d
/// into a `Send` [`JointSample`]. Every field is derived deterministically from the
/// joint's index in [`JointSpec::new`], so no RNG is involved.
struct JointSpec {
    /// Joint name, copied into each [`JointSample`].
    name: &'static str,
    /// Centre of the position swing, in radians.
    base: f64,
    /// Half-amplitude of the position swing, in radians.
    amp: f64,
    /// Oscillation frequency, in hertz.
    freq: f64,
    /// Phase offset, in radians, so joints do not move in lockstep.
    phase: f64,
    /// Baseline effort, in Nm — the resting torque this joint always carries.
    effort_base: f64,
    /// Effort envelope amplitude, in Nm — added to the baseline scaled by
    /// `|sin(...)|`. Tuned per joint so some peak past the WARN/CRIT thresholds.
    effort_amp: f64,
}

impl JointSpec {
    /// Build a joint's signal shape deterministically from its `index` within its
    /// subsystem and its `name`. Deriving every parameter from `index` means no RNG
    /// and reproducible motion, while the spread of `phase`/`freq`/effort makes
    /// neighbouring joints move out of step *and* makes a subset cross the effort
    /// thresholds.
    fn new(index: usize, name: &'static str) -> Self {
        let i = index as f64;
        Self {
            name,
            // A gentle per-joint bias so resting positions differ.
            base: 0.10 * (i % 5.0) - 0.20,
            // Amplitudes stay in a plausible joint range (~0.20–0.35 rad).
            amp: 0.20 + 0.05 * (i % 4.0),
            // Frequencies fan out (~0.15–0.25 Hz) so periods don't align.
            freq: 0.15 + 0.05 * (i % 3.0),
            // Per-joint phase offset: the key to breaking lockstep.
            phase: i * 0.5,
            // Resting effort fans out 4–14 Nm — comfortably under WARN (30 Nm).
            effort_base: 4.0 + 2.0 * (i % 6.0),
            // Envelope amplitude 12–36 Nm; on the higher joints (and high baseline)
            // the |sin| peaks push effort past WARN (30 Nm) and CRIT (42.5 Nm), so
            // the severity coloring is visibly exercised.
            effort_amp: 12.0 + 4.0 * (i % 7.0),
        }
    }

    /// Sample this joint at elapsed time `t` (seconds) into a `Send` [`JointSample`].
    /// Velocity is the **analytic derivative** of position, so the two are
    /// physically consistent (velocity crosses zero at position peaks). Effort is a
    /// bounded `effort_base + effort_amp * |sin|` envelope — always positive, and
    /// peaking past the WARN/CRIT thresholds on the busier joints.
    fn sample(&self, t: f64) -> JointSample {
        let omega = TAU * self.freq;
        let angle = omega * t + self.phase;
        let position = self.base + self.amp * angle.sin();
        // d/dt of `amp * sin(omega*t + phase)` is `amp * omega * cos(...)`.
        let velocity = self.amp * omega * angle.cos();
        let effort = self.effort_base + self.effort_amp * angle.sin().abs();
        JointSample {
            name: self.name.to_string(),
            position,
            velocity,
            effort,
        }
    }
}

/// The static description of one subsystem on the producer: a name and its joint
/// specs. Sampled each tick into a `Send` [`Subsystem`].
struct SubsystemSpec {
    /// Display name, copied into each sampled [`Subsystem`].
    name: &'static str,
    /// The joint specs, each carrying its index-derived signal shape.
    joints: Vec<JointSpec>,
}

impl SubsystemSpec {
    /// Build a subsystem spec from its name and joint names, assigning each joint an
    /// index-derived signal shape via [`JointSpec::new`].
    fn new(name: &'static str, joint_names: &[&'static str]) -> Self {
        let joints = joint_names
            .iter()
            .enumerate()
            .map(|(index, joint_name)| JointSpec::new(index, joint_name))
            .collect();
        Self { name, joints }
    }

    /// Sample every joint at time `t` into a `Send` [`Subsystem`] ready for the
    /// channel.
    fn sample(&self, t: f64) -> Subsystem {
        Subsystem {
            name: self.name.to_string(),
            joints: self.joints.iter().map(|j| j.sample(t)).collect(),
        }
    }
}

/// The fixed catalog of subsystems the simulated robot exposes — the mirror of
/// ex05's set, with deliberately varied joint counts (3..=12) so switching the
/// active subsystem visibly changes the joint table and exercises the re-seat clamp.
fn subsystem_catalog() -> Vec<SubsystemSpec> {
    vec![
        SubsystemSpec::new(
            "Left Arm",
            &[
                "l_shoulder_pan",
                "l_shoulder_lift",
                "l_upper_arm_roll",
                "l_elbow_flex",
                "l_forearm_roll",
                "l_wrist_flex",
                "l_wrist_roll",
            ],
        ),
        SubsystemSpec::new(
            "Right Arm",
            &[
                "r_shoulder_pan",
                "r_shoulder_lift",
                "r_upper_arm_roll",
                "r_elbow_flex",
                "r_forearm_roll",
                "r_wrist_flex",
                "r_wrist_roll",
            ],
        ),
        SubsystemSpec::new(
            "Left Hand",
            &[
                "l_thumb_cmc",
                "l_thumb_mcp",
                "l_thumb_ip",
                "l_index_mcp",
                "l_index_pip",
                "l_index_dip",
                "l_middle_mcp",
                "l_middle_pip",
                "l_ring_mcp",
                "l_ring_pip",
                "l_pinky_mcp",
                "l_pinky_pip",
            ],
        ),
        SubsystemSpec::new(
            "Right Hand",
            &[
                "r_thumb_cmc",
                "r_thumb_mcp",
                "r_thumb_ip",
                "r_index_mcp",
                "r_index_pip",
                "r_index_dip",
                "r_middle_mcp",
                "r_middle_pip",
                "r_ring_mcp",
                "r_ring_pip",
                "r_pinky_mcp",
                "r_pinky_pip",
            ],
        ),
        SubsystemSpec::new("Torso", &["torso_yaw", "torso_pitch", "torso_lift"]),
        SubsystemSpec::new("Head", &["head_pan", "head_tilt", "head_roll", "neck_lift"]),
        SubsystemSpec::new(
            "Mobile Base",
            &[
                "front_left_wheel",
                "front_right_wheel",
                "rear_left_wheel",
                "rear_right_wheel",
                "caster_swivel",
            ],
        ),
    ]
}

/// Spawn the background **robot producer** as a [`tokio::spawn`]ed task and return
/// the receiving half of the channel it sends on.
///
/// Unlike [`system::spawn_system_producer`](crate::system::spawn_system_producer)
/// (a dedicated OS thread, forced by its `!Send` GPU backend), this is a plain async
/// task: the simulated source is pure `Send` data, so it can live on the tokio
/// runtime and drive a [`tokio::time::interval`]. See the module docs for why, and
/// for how a real iceoryx/EtherCAT source would instead mirror the system producer's
/// blocking-thread shape.
///
/// Each tick: advance the interval, compute the current snapshot from `t =
/// start.elapsed()`, and `send` it. On `Err` (receiver dropped = UI quit) it
/// `break`s, ending the task cleanly.
pub fn spawn_robot_producer() -> mpsc::Receiver<RobotSnapshot> {
    let (tx, rx) = mpsc::channel::<RobotSnapshot>(ROBOT_CHANNEL_CAPACITY);

    tokio::spawn(async move {
        // The catalog (and its `!`-free specs) lives entirely inside this task; only
        // the sampled `Send` snapshots cross the channel.
        let catalog = subsystem_catalog();
        let start = Instant::now();
        let mut interval = tokio::time::interval(PRODUCER_INTERVAL);

        loop {
            interval.tick().await;

            let t = start.elapsed().as_secs_f64();
            let snapshot = RobotSnapshot {
                subsystems: catalog.iter().map(|s| s.sample(t)).collect(),
            };

            // If the UI dropped the receiver (quit), `send` errors — break so the
            // task ends cleanly instead of looping forever.
            if tx.send(snapshot).await.is_err() {
                break;
            }
        }
    });

    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effort_severity_maps_and_clamps() {
        assert_eq!(effort_severity(0.0), 0.0);
        assert_eq!(effort_severity(EFFORT_FULL_SCALE_NM), 100.0);
        assert_eq!(effort_severity(EFFORT_FULL_SCALE_NM / 2.0), 50.0);
        // Saturates instead of exceeding 100 / going negative.
        assert_eq!(effort_severity(EFFORT_FULL_SCALE_NM * 10.0), 100.0);
        assert_eq!(effort_severity(-5.0), 0.0);
    }

    #[test]
    fn velocity_is_zero_at_position_peak() {
        // At the position peak `sin(angle) == 1`, so `cos(angle) == 0` and the
        // analytic velocity must vanish. Choosing a joint and a `t` that hits the
        // peak proves position/velocity stay physically consistent.
        let spec = JointSpec::new(0, "test_joint");
        let omega = TAU * spec.freq;
        // Solve omega*t + phase = PI/2 (the first sine peak) for t.
        let t = (std::f64::consts::FRAC_PI_2 - spec.phase) / omega;
        let s = spec.sample(t);
        assert!(
            s.velocity.abs() < 1e-9,
            "velocity must be ~0 at the position peak, got {}",
            s.velocity
        );
    }

    #[test]
    fn effort_is_bounded_and_crosses_thresholds() {
        // Sweep time across a full slow period and confirm every joint's effort
        // stays positive and that the busiest joints climb past the CRIT threshold,
        // so the severity coloring is genuinely exercised at runtime.
        let catalog = subsystem_catalog();
        let mut saw_crit = false;
        let crit_nm = crate::theme::Theme::CRIT / 100.0 * EFFORT_FULL_SCALE_NM;

        for step in 0..2000 {
            let t = step as f64 * 0.05;
            for sub in &catalog {
                for joint in &sub.joints {
                    let s = joint.sample(t);
                    assert!(s.effort >= 0.0, "effort must never be negative");
                    if s.effort >= crit_nm {
                        saw_crit = true;
                    }
                }
            }
        }
        assert!(
            saw_crit,
            "some joint must cross the CRIT effort threshold so red coloring is observable"
        );
    }

    #[test]
    fn catalog_has_varied_joint_counts() {
        let catalog = subsystem_catalog();
        assert!(catalog.len() >= 6, "expected a handful of subsystems");
        let counts: Vec<usize> = catalog.iter().map(|s| s.joints.len()).collect();
        let min = counts.iter().copied().min().unwrap_or(0);
        let max = counts.iter().copied().max().unwrap_or(0);
        assert!(
            min != max,
            "joint counts must vary so switching changes the table length"
        );
    }
}
