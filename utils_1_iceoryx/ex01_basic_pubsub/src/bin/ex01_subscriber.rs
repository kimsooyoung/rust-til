//! Part of `ex01_basic_pubsub` — the most minimal iceoryx2 round-trip. This
//! binary is the subscriber side.
//!
//! It opens the same pub/sub service as `ex01_publisher`, polls every 100 ms,
//! prints each `SensorReading` it sees, and exits after 10 samples or a hard
//! 5-second wall-clock timeout — whichever comes first. The timeout is a
//! belt-and-braces guard so that, if the publisher never starts, this binary
//! still terminates cleanly rather than hanging indefinitely.
//!
//! Pairs with `ex01_publisher` over the service name
//! `utils_1_iceoryx/ex01_basic`. The dispatcher starts this binary first.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex01_basic_pubsub --bin ex01_subscriber   # in pane 1
//! cargo run -p ex01_basic_pubsub --bin ex01_publisher    # in pane 2
//! ```

use core::time::Duration;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::SensorReading;

// Service name + buffer settings must match the publisher exactly. iceoryx2
// derives the SHM segment identity from these values, so any drift would
// result in the two processes opening unrelated segments.
const SERVICE: &str = "utils_1_iceoryx/ex01_basic";
const CYCLE: Duration = Duration::from_millis(100);
const TARGET_SAMPLES: u64 = 10;
const HARD_TIMEOUT: Duration = Duration::from_secs(5);

fn main() {
    shared::section("ex01 subscriber");

    // A Node is the per-process owner of all iceoryx2 entities. `ipc::Service`
    // selects the cross-process backend so we can talk to a publisher running
    // in a different OS process.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex01 subscriber: create node");
    // The service config below must match the publisher's bit for bit —
    // otherwise `open_or_create` would create a second, incompatible
    // service rather than joining the existing one.
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        // History 8: if the publisher already sent samples before we joined,
        // we still receive the most recent 8.
        .history_size(8)
        // 8-slot per-subscriber queue; with `safe_overflow=true` the oldest
        // samples are dropped if we cannot keep up. At 10 Hz that never
        // happens in this example.
        .subscriber_max_buffer_size(8)
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex01 subscriber: open service");
    // A subscriber port is the handle used to dequeue samples from the SHM
    // ring buffer. One service can support many subscriber ports.
    let subscriber = service
        .subscriber_builder()
        .create()
        .expect("ex01 subscriber: create subscriber");

    let deadline = Instant::now() + HARD_TIMEOUT;
    let mut received: u64 = 0;

    while received < TARGET_SAMPLES && Instant::now() < deadline {
        // `node.wait(cycle)` sleeps for the cycle while servicing any
        // internal iceoryx2 bookkeeping. Returning `Err` means the Node
        // has been instructed to shut down (e.g. via Ctrl-C), so we bail.
        if node.wait(CYCLE).is_err() {
            break;
        }
        // Drain everything available on this tick. `receive()` returns
        // `Ok(Some(sample))` if there is a sample, `Ok(None)` if the
        // ring buffer is currently empty. The `Sample` is a *borrow* into
        // the publisher-side SHM page — no copy has occurred.
        while let Some(sample) = subscriber.receive().expect("ex01 subscriber: receive") {
            // `sample.payload()` returns `&SensorReading` pointing directly
            // at the SHM-backed slot. Reading is essentially free.
            let r: &SensorReading = sample.payload();
            println!(
                "sub  seq={:>2}  x={:>5.1}  y={:>5.1}  z={:>5.1}",
                r.seq, r.x, r.y, r.z
            );
            received += 1;
            // `sample` is dropped at the end of this scope iteration,
            // which returns the slot to the ring buffer.
        }
    }

    println!("\nex01 subscriber: received {received} samples, exiting.");
}
