//! Headless publisher binary: publishes simulated robot joint angles over ZMQ PUB.
//!
//! ## Message format (wire protocol)
//! One ZMQ string frame per sample, framed by [`project_robot_joint_pubsub::encode`]
//! as `"{topic} {json}"`, where `{json}` is a serialized `RobotState`.
//!
//! ## Timing
//! This is deliberately a plain synchronous loop — `zmq::Socket::send` is a
//! blocking C binding, so an async runtime here would only be overhead while
//! still blocking its worker thread when the PUB high-water mark is reached.
//! The loop sleeps to an absolute deadline (`start + n * interval`) rather than
//! sleeping *after* the work, so the sample period does not drift with the cost
//! of serializing, sending and logging.

use anyhow::Result;
use clap::Parser;
use project_robot_joint_pubsub::{JointAngles, RobotState, encode};
use std::thread::sleep;
use std::time::{Duration, Instant};
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;
use zmq::Context;

#[derive(Parser)]
#[command(name = "publisher")]
#[command(about = "Robot joint angles publisher using ZMQ")]
struct Cli {
    /// ZMQ bind address (default: tcp://*:5555)
    #[arg(short, long, default_value = "tcp://*:5555")]
    bind: String,
    /// Publish topic prefix (default: robot_joints)
    #[arg(short, long, default_value = "robot_joints")]
    topic: String,
    /// Publishing interval in milliseconds (default: 100)
    #[arg(short, long, default_value_t = 100)]
    interval: u64,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let interval_ms = cli.interval.max(1);

    info!(bind = %cli.bind, topic = %cli.topic, interval_ms = cli.interval, "starting publisher");

    let ctx = Context::new();
    let socket = ctx.socket(zmq::PUB)?;
    socket.bind(&cli.bind)?;

    // Give subscribers time to connect (ZMQ PUB drops messages with no peers).
    info!("waiting for subscribers to connect");
    sleep(Duration::from_millis(500));

    let joint_name = "ball_joint";
    info!(joint = joint_name, "publishing joint angles");

    let start = Instant::now();
    let mut seq = 0u64;

    loop {
        seq += 1;

        // Simulated single-DoF motion; the phase is derived from `seq` so the
        // waveform stays reproducible regardless of scheduling jitter.
        let t = seq as f64 * 0.01;
        let angle_rad = t.sin() * 2.0;
        let velocity = t.cos() * 0.1;
        let torque = (t * 2.0).sin() * 0.5;

        let robot_state = RobotState {
            seq,
            robot_id: "ball_robot".to_string(),
            joints: vec![JointAngles {
                seq,
                joint_name: joint_name.to_string(),
                angle_rad,
                velocity,
                torque,
            }],
        };

        match encode(&cli.topic, &robot_state) {
            Ok(frame) => {
                if let Err(e) = socket.send(&frame, 0) {
                    warn!(error = %e, seq, "failed to send frame");
                } else {
                    info!(
                        seq,
                        joint = joint_name,
                        angle_rad = format_args!("{angle_rad:.3}"),
                        velocity = format_args!("{velocity:.3}"),
                        torque = format_args!("{torque:.2}"),
                        "published"
                    );
                }
            }
            Err(e) => warn!(error = %e, seq, "failed to serialize state"),
        }

        // Absolute deadline: no drift accumulation. If a cycle overran, the
        // missed cycles are DROPPED — `seq` is resynchronized to the wall clock
        // so the next iteration lands on the next *future* deadline. Catching up
        // would burst every skipped pose back-to-back at full speed, which on a
        // joint stream is a violent slew command. A stale pose has no value.
        let now = Instant::now();
        let deadline = start + Duration::from_millis(interval_ms.saturating_mul(seq));
        match deadline.checked_duration_since(now) {
            Some(remaining) => sleep(remaining),
            None => seq = (now - start).as_millis() as u64 / interval_ms,
        }
    }
}
