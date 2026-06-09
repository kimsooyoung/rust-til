//! ex04 — Advanced robot debug session, saved to an `.rrd` file
//!
//! A larger, "real debugging session" example that combines everything from the
//! earlier chapters and writes the result to disk instead of spawning a viewer.
//! Unlike ex01–ex03 (which call `spawn()`), this one uses
//! `RecordingStreamBuilder::save(path)` to produce a self-contained `.rrd` you
//! can replay later with the rerun viewer (`rerun recording.rrd`).
//!
//! What it logs:
//!   * Static scene (logged once via `log_static`, so it persists on every frame):
//!     a `world` coordinate frame, three RGB marker `Points3D`, and a simple
//!     `robot/{base,shoulder,elbow,wrist}` kinematic chain as `Transform3D`
//!     translations.
//!   * Per-frame timeline data (100 frames on the "frame" timeline): a sine
//!     `Scalars` joint signal, an animated end-effector `Points3D` tracing a
//!     circle, a growing `LineStrips3D` trail, and an animated `camera/rgb`
//!     `Image` (a moving RGB gradient, not a flat fill).
//!
//! Run with `just run_ex04` (or `cargo run --release --bin ex04 [path]`); it
//! takes an optional output path (default `recording.rrd`) and writes the file
//! without launching anything. Replay with `just replay_ex04` (or
//! `rerun recording.rrd`); the viewer must be installed via
//! `just install-viewer` / `cargo install rerun-cli --locked`.

use rerun::{
    RecordingStreamBuilder,
    archetypes::{Image, LineStrips3D, Points3D, Scalars, Transform3D},
    components::Color,
};

// RGB camera frame dimensions for the synthetic `camera/rgb` stream.
const IMG_WIDTH: usize = 640;
const IMG_HEIGHT: usize = 480;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Optional CLI arg: output path for the recording (defaults to recording.rrd)
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "recording.rrd".to_string());

    // Stream to an .rrd file on disk instead of spawning the viewer
    let rec = RecordingStreamBuilder::new("robot_session").save(&path)?;

    // --- Static scene: logged once, visible at every point on the timeline ---

    // World coordinate frame at the origin (identity transform)
    rec.log_static("world", &Transform3D::from_translation([0.0, 0.0, 0.0]))?;

    // Three RGB reference markers (same trio as ex01)
    let markers = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let marker_colors = vec![
        Color::from_rgb(255, 0, 0),
        Color::from_rgb(0, 255, 0),
        Color::from_rgb(0, 0, 255),
    ];
    rec.log_static(
        "world/markers",
        &Points3D::new(markers)
            .with_colors(marker_colors)
            .with_radii([0.05]),
    )?;

    // A simple kinematic chain expressed as per-link translations
    rec.log_static(
        "robot/base",
        &Transform3D::from_translation([0.0, 0.0, 0.0]),
    )?;
    rec.log_static(
        "robot/shoulder",
        &Transform3D::from_translation([0.0, 0.0, 0.3]),
    )?;
    rec.log_static(
        "robot/elbow",
        &Transform3D::from_translation([0.0, 0.5, 0.0]),
    )?;
    rec.log_static(
        "robot/wrist",
        &Transform3D::from_translation([0.0, 0.3, 0.0]),
    )?;

    // --- Per-frame data on the "frame" timeline ---

    // Accumulate the end-effector path so the trail grows one vertex per frame
    let mut trail: Vec<[f32; 3]> = Vec::with_capacity(100);

    // Reusable RGB buffer for the synthetic camera frame
    let mut img_buf = vec![0u8; IMG_WIDTH * IMG_HEIGHT * 3];

    for t in 0..100 {
        // Pin every log below to this point on the "frame" timeline
        rec.set_time_sequence("frame", t);

        // Joint signal: a plain sine wave keyed off the frame index
        let angle = (t as f64 * 0.1).sin();
        rec.log("joint/angle", &Scalars::new([angle]))?;

        // Circular end-effector motion in the XY plane (flat z), like ex03
        let x = (t as f32 * 0.05).cos();
        let y = (t as f32 * 0.05).sin();
        let pos = [x, y, 0.0];
        rec.log(
            "ee",
            &Points3D::new([pos])
                .with_colors([Color::from_rgb(0, 255, 0)])
                .with_radii([0.05]),
        )?;

        // Append to the path and re-log the whole trail as one growing polyline
        trail.push(pos);
        rec.log(
            "ee/trail",
            &LineStrips3D::new([trail.clone()]).with_colors([Color::from_rgb(80, 160, 255)]),
        )?;

        // Animated RGB camera frame: a moving gradient that shifts with `t`
        // (sine in x/y plus a global phase) so the image is never a flat fill.
        let phase = t as f32 * 0.15;
        for py in 0..IMG_HEIGHT {
            let gy = py as f32 / IMG_HEIGHT as f32;
            for px in 0..IMG_WIDTH {
                let gx = px as f32 / IMG_WIDTH as f32;
                let idx = (py * IMG_WIDTH + px) * 3;
                let r = (gx * std::f32::consts::TAU + phase).sin() * 0.5 + 0.5;
                let g = (gy * std::f32::consts::TAU + phase).sin() * 0.5 + 0.5;
                let b = phase.sin() * 0.5 + 0.5;
                img_buf[idx] = (r * 255.0) as u8;
                img_buf[idx + 1] = (g * 255.0) as u8;
                img_buf[idx + 2] = (b * 255.0) as u8;
            }
        }
        rec.log(
            "camera/rgb",
            &Image::from_rgb24(img_buf.clone(), [IMG_WIDTH as u32, IMG_HEIGHT as u32]),
        )?;
    }

    // The .rrd is flushed on drop; no long sleep is needed since we are not
    // keeping a spawned viewer alive.
    println!(
        "Wrote recording to {path}. Replay it with `just replay_ex04` \
         (or `rerun {path}`)."
    );

    Ok(())
}
