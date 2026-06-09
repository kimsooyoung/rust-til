//! ex03 — Animated end-effector trajectory (MuJoCo/Isaac-style)
//!
//! Simulates a robot end-effector (EE) tracing a circle in the XY plane, the way
//! you might visualize a manipulator tip while replaying a MuJoCo or Isaac Sim
//! rollout. Each frame advances the "frame" timeline (`set_time_sequence`), logs
//! the current EE position as a single `Points3D`, and grows a `LineStrips3D`
//! "trail" so the full swept path stays visible as the point moves.
//!
//! Run with `just run_ex03` (or `cargo run --release --bin ex03`). The viewer
//! must be installed: `just install-viewer` or `cargo install rerun-cli --locked`.

use rerun::{
    RecordingStreamBuilder,
    archetypes::{LineStrips3D, Points3D},
    components::Color,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Connect to the rerun viewer
    let rec = RecordingStreamBuilder::new("rerun_ee").spawn()?;

    // Accumulate the EE path so the trail grows one vertex per frame
    let mut trail: Vec<[f32; 3]> = Vec::with_capacity(130);

    // Step the "frame" timeline forward, moving the EE one step per frame
    for i in 0..130 {
        // Pin every log below to this point on the "frame" timeline
        rec.set_time_sequence("frame", i);

        // Circular EE motion in the XY plane (z stays flat at 0)
        let x = (i as f32 * 0.05).cos();
        let y = (i as f32 * 0.05).sin();
        let pos = [x, y, 0.0];

        // Log the current EE position as a fat green point
        rec.log(
            "ee",
            &Points3D::new([pos])
                .with_colors([Color::from_rgb(0, 255, 0)])
                .with_radii([0.05]),
        )?;

        // Append to the path and re-log the whole trail as one polyline
        trail.push(pos);
        rec.log(
            "ee/trail",
            &LineStrips3D::new([trail.clone()]).with_colors([Color::from_rgb(80, 160, 255)]),
        )?;

        // Pace the stream so the viewer animates the motion over time
        std::thread::sleep(std::time::Duration::from_millis(30));
    }

    // Keep the process alive briefly so the spawned viewer stays connected
    std::thread::sleep(std::time::Duration::from_secs(8));

    // Teaching note: scrub the Timeline slider to replay the EE trajectory.
    println!(
        "Done. In the viewer, drag the Timeline slider (the 'frame' timeline) to \
         replay the end-effector tracing its circular path, with the trail showing \
         the full swept trajectory."
    );

    Ok(())
}
