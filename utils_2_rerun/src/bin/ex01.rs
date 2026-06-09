//! ex01 — Points + Coordinate Frame
//!
//! The "hello world" of rerun: connect to the viewer, log a `world` coordinate
//! frame (`Transform3D` at the origin), then log three RGB-colored 3D points
//! (`Points3D`) under `world/points`. `RecordingStreamBuilder::spawn()` launches
//! the installed rerun viewer CLI and streams the log to it.
//!
//! Run with `just run_ex01` (or `cargo run --release --bin ex01`). The viewer
//! must be installed: `just install-viewer` or `cargo install rerun-cli --locked`.

use rerun::{
    RecordingStreamBuilder,
    archetypes::{Points3D, Transform3D},
    components::Color,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Connect to the rerun viewer
    let rec = RecordingStreamBuilder::new("rerun_basic").spawn()?;

    // Create the world coordinate frame
    rec.log("world", &Transform3D::from_translation([0.0, 0.0, 0.0]))?;

    // Log three points (origin, +X, +Y)
    let points = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let colors = vec![
        Color::from_rgb(255, 0, 0),
        Color::from_rgb(0, 255, 0),
        Color::from_rgb(0, 0, 255),
    ];
    rec.log(
        "world/points",
        &Points3D::new(points).with_colors(colors).with_radii([0.05]),
    )?;

    // Keep the process alive so the spawned viewer stays connected
    std::thread::sleep(std::time::Duration::from_secs(100));

    Ok(())
}
