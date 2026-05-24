//! Part of `ex04_message_loss` — demonstrates how a too-small buffer plus a
//! slow consumer plus `safe_overflow=true` produces visible message loss.
//! This binary is the publisher.
//!
//! It publishes a `SensorReading` every 1 ms for 2 s — roughly 2000 samples.
//! The `seq` field is incremented monotonically, in-band, so the subscriber
//! can detect drops directly by looking at gaps in the received sequence
//! numbers (no out-of-band counter required).
//!
//! Pairs with `ex04_subscriber` over the service name
//! `utils_1_iceoryx/ex04_message_loss`. The teaching pair lives in the
//! subscriber: this binary's only job is to produce a fast, predictable
//! stream.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex04_message_loss --bin ex04_subscriber   # in pane 1
//! cargo run -p ex04_message_loss --bin ex04_publisher    # in pane 2
//! ```

use core::time::Duration;
use std::thread;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::SensorReading;

const SERVICE: &str = "utils_1_iceoryx/ex04_message_loss";
// 1 kHz nominal publish rate — fast enough that the subscriber's 50 Hz poll
// cannot possibly keep up given the tiny buffer below.
const PUBLISH_CYCLE: Duration = Duration::from_millis(1);
const TOTAL_DURATION: Duration = Duration::from_millis(2000);
// Deliberately small: 8 slots. Combined with the subscriber's 20 ms cycle
// (i.e. ~20 unread samples accrue between polls), this guarantees overflow
// and is the whole point of the example.
const BUFFER_SIZE: usize = 8;

fn main() {
    shared::section("ex04 publisher");

    // Subscriber goes first; give it time to attach.
    thread::sleep(Duration::from_millis(800));

    // Standard Node + cross-process service setup.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex04 publisher: create node");
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        // history_size(0): no replay; the subscriber's measurement starts
        // when its poll loop starts.
        .history_size(0)
        .subscriber_max_buffer_size(BUFFER_SIZE)
        // safe_overflow=true: when the subscriber's queue is full, the
        // OLDEST queued sample is silently overwritten by the newest. The
        // publisher itself never blocks or errors, so this loop runs at a
        // clean 1 kHz regardless of how far behind the subscriber falls.
        // The information loss happens INVISIBLY at the queue boundary.
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex04 publisher: open service");
    let publisher = service
        .publisher_builder()
        .create()
        .expect("ex04 publisher: create publisher");

    let started = Instant::now();
    let mut seq: u64 = 0;

    while started.elapsed() < TOTAL_DURATION {
        seq += 1;
        let sample = publisher
            .loan_uninit()
            .expect("ex04 publisher: loan_uninit");
        // `write_payload` for a small POD payload — same shortcut as ex01.
        // The `seq` field is the in-band counter the subscriber uses to
        // detect dropped samples.
        let sample = sample.write_payload(SensorReading {
            seq,
            nanos: 0,
            x: seq as f64,
            y: 0.0,
            z: 0.0,
        });
        sample.send().expect("ex04 publisher: send");

        if node.wait(PUBLISH_CYCLE).is_err() {
            break;
        }
    }

    println!("\nex04 publisher: published {seq} samples.");
}
