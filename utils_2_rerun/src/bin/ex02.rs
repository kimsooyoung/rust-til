//! ex02 — Time axis, `set_time_sequence` + `Scalars`
//!
//! Demonstrates rerun's temporal model: instead of logging everything at once,
//! we advance a custom integer timeline ("frame") with `set_time_sequence` and
//! log one `Scalars` sample per step. The viewer then offers a Timeline slider
//! you can scrub to replay the signal frame by frame.
//!
//! Run with `just run_ex02` (or `cargo run --release --bin ex02`). The viewer
//! must be installed: `just install-viewer` or `cargo install rerun-cli --locked`.

use rerun::{RecordingStreamBuilder, archetypes::Scalars};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Connect to the rerun viewer
    let rec = RecordingStreamBuilder::new("rerun_time").spawn()?;

    // Step the "frame" timeline forward and log one scalar sample per frame
    for t in 0..100 {
        // Pin every log below to this point on the "frame" timeline
        rec.set_time_sequence("frame", t);

        // A simple sine wave keyed off the frame index
        let angle = (t as f64 * 0.1).sin();
        rec.log("joint/angle", &Scalars::new([angle]))?;

        // Pace the stream so the viewer shows the signal building up over time
        std::thread::sleep(std::time::Duration::from_millis(30));
    }

    // Keep the process alive briefly so the spawned viewer stays connected
    std::thread::sleep(std::time::Duration::from_secs(8));

    // Teaching note: scrub the Timeline slider to replay the logged signal.
    println!(
        "Done. In the viewer, drag the Timeline slider (the 'frame' timeline) \
         to scrub through the 100 logged samples."
    );

    Ok(())
}
