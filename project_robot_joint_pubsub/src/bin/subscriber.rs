//! Subscriber binary: receives robot joint angles via ZMQ and visualizes them in MuJoCo.
//!
//! Behind the scenes (high level):
//! - Loads an MJCF model from disk (supports `<include .../>`).
//! - Starts MuJoCo's C++ viewer (via `mujoco-rs` `cpp-viewer` feature).
//! - Receives `RobotState` messages and applies joint positions/velocities into `MjData`.
//! - Each loop: drain to newest message → sync viewer → render UI → run `mj_forward`
//!   (no time integration).
//!
//! ## Latency
//! This is a pose viewer, not a recorder: only the most recent sample matters.
//! The socket is put in `conflate` mode (ZMQ keeps a single message) and each
//! frame drains the queue to the newest frame, so the displayed pose cannot
//! fall behind real time if the publisher outruns the render loop.

use anyhow::Result;
use clap::Parser;
use project_robot_joint_pubsub::decode;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;
use tracing::{error, info, trace, warn};
use tracing_subscriber::EnvFilter;
use zmq::Context;

use mujoco_rs::cpp_viewer::MjViewerCpp;
use mujoco_rs::prelude::*;

#[derive(Parser)]
#[command(name = "subscriber")]
#[command(about = "Robot joint angles subscriber with MuJoCo visualization")]
struct Cli {
    /// ZMQ connect address (default: tcp://localhost:5555)
    #[arg(short, long, default_value = "tcp://localhost:5555")]
    connect: String,
    /// Filter topic (default: robot_joints)
    #[arg(short, long, default_value = "robot_joints")]
    topic: String,
    /// MJCF model path (supports `<include/>`), relative to `project_robot_joint_pubsub/` (lives under `third-party/`)
    #[arg(
        long,
        default_value = "../third-party/pro-models/example/scenes/left_hand_scene.xml"
    )]
    model: PathBuf,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();

    info!(
        connect = %cli.connect,
        topic = %cli.topic,
        model = %cli.model.display(),
        "starting subscriber with MuJoCo visualization"
    );

    // Load MuJoCo model and create data.
    // Use `from_xml(path)` (file-based) so MuJoCo can resolve `<include file="..."/>`
    // relative to the MJCF file location.
    info!("loading MuJoCo model");
    let model_path = std::fs::canonicalize(&cli.model).map_err(|e| {
        anyhow::anyhow!(
            "Failed to resolve model path '{}': {e}",
            cli.model.display()
        )
    })?;
    let model = MjModel::from_xml(&model_path)
        .map_err(|e| anyhow::anyhow!("Failed to load MJCF '{}': {:?}", model_path.display(), e))?;
    let mut data = MjData::new(&model);

    // Cache joint handles once (avoids repeated `mj_name2id` calls on every message).
    // This is important for hand models with many joints at higher publish rates.
    let mut joint_cache: HashMap<String, MjJointDataInfo> = HashMap::new();
    let njnt = model.ffi().njnt.max(0) as usize;
    for id in 0..njnt {
        let Some(name) = model.id_to_name(MjtObj::mjOBJ_JOINT, id as i32) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        if let Some(info) = data.joint(name) {
            joint_cache.insert(name.to_string(), info);
        }
    }

    info!("launching MuJoCo C++ viewer");
    let mut viewer = MjViewerCpp::launch_passive(&model, &data, 100);

    let timestep = model.opt().timestep;

    info!("connecting to ZMQ publisher");
    let ctx = Context::new();
    let socket = ctx.socket(zmq::SUB)?;
    // `conflate` must be set BEFORE `connect`: ZMQ then keeps only the newest
    // message, which is the correct policy for a pose stream.
    socket.set_conflate(true)?;
    socket.connect(&cli.connect)?;
    socket.set_subscribe(cli.topic.as_bytes())?;

    info!("ready, waiting for joint data");

    // Main loop: apply the newest available pose and render.
    while viewer.running() {
        // Drain to the newest frame. `conflate` above is the primary defense
        // (ZMQ keeps only the newest message); this loop is a cheap backstop for
        // transports that do not honor conflate — redundant but harmless.
        //
        // Note there is deliberately no `seq` monotonicity guard: TCP preserves
        // ordering and conflate + drain already mean "newest only", whereas a
        // high-water mark would make the viewer permanently deaf after a
        // publisher restart (publishers restart `seq` at 1).
        let mut latest = None;
        loop {
            match socket.recv_string(zmq::DONTWAIT) {
                Ok(Ok(msg)) => latest = Some(msg),
                Ok(Err(_)) => warn!("discarding frame with invalid UTF-8"),
                Err(zmq::Error::EAGAIN) => break,
                Err(e) => {
                    error!(error = %e, "ZMQ receive error");
                    break;
                }
            }
        }

        if let Some(msg) = latest {
            match decode(&cli.topic, &msg) {
                Some(Ok(robot_state)) => {
                    // Apply joint updates by name.
                    //
                    // Notes:
                    // - Many hand joints are hinge joints (1 DoF): `qpos[0]` is the angle,
                    //   `qvel[0]` is angular velocity.
                    // - For more complex joints (e.g. `free` or `ball`), this simplistic
                    //   mapping won't be sufficient. We intentionally "best-effort" update
                    //   only the first DoF if present.
                    for joint in &robot_state.joints {
                        let Some(joint_info) = joint_cache.get(&joint.joint_name) else {
                            continue;
                        };

                        let mut view = joint_info.view_mut(&mut data);
                        if let Some(qpos0) = view.qpos.get_mut(0) {
                            *qpos0 = joint.angle_rad;
                        }
                        if let Some(qvel0) = view.qvel.get_mut(0) {
                            *qvel0 = joint.velocity;
                        }
                    }

                    // Deliberately `trace!` and not `info!`: logging at publish rate
                    // measurably slows the render loop. Enable with RUST_LOG=trace.
                    trace!(
                        seq = robot_state.seq,
                        joints = robot_state.joints.len(),
                        "applied"
                    );
                }
                Some(Err(e)) => error!(error = %e, "failed to parse JSON payload"),
                None => {} // Frame for another topic (SUB filters by prefix).
            }
        }

        // Sync and render C++ viewer (sync doesn't take parameters, render needs explicit call).
        // Order: sync -> render -> forward -> sleep
        viewer.sync();
        viewer.render(true); // render on screen and update the fps timer

        // For pose visualization driven by external joint angles, we do *not* integrate time.
        // `forward()` updates all derived quantities (kinematics/dynamics) from the current state.
        data.forward();

        // Sleep to match simulation timestep.
        std::thread::sleep(Duration::from_secs_f64(timestep));
    }

    info!("viewer closed, exiting");
    Ok(())
}
