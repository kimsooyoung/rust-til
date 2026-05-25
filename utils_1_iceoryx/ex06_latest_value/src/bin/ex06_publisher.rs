//! Part of `ex06_latest_value` — the "latest-value cache" pattern. With
//! `subscriber_max_buffer_size(1)` and `safe_overflow=true`, the queue is
//! permanently a single slot that the publisher continually overwrites,
//! so a slow subscriber always reads the FRESHEST sample (and only ever
//! the freshest) at the cost of large gaps in the seq stream.
//!
//! This binary is the publisher: 100 Hz (10 ms cycle) for 3 s, ~300
//! samples nominal. The `seq` field is incremented monotonically and
//! `x = seq as f64`, so the subscriber can see directly how far ahead the
//! freshest visible sample is from whatever it last consumed.
//!
//! Pairs with `ex06_subscriber` over the service name
//! `utils_1_iceoryx/ex06_latest`.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex06_latest_value --bin ex06_subscriber   # pane 1
//! cargo run -p ex06_latest_value --bin ex06_publisher    # pane 2
//! ```

use core::time::Duration;
use std::thread;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::SensorReading;

const SERVICE: &str = "utils_1_iceoryx/ex06_latest";
// 100 Hz — 10× faster than the subscriber, plenty of overwrite traffic.
const PUBLISH_CYCLE: Duration = Duration::from_millis(10);
const TOTAL_DURATION: Duration = Duration::from_millis(3000);
// Buffer of exactly ONE: the queue never holds more than the most recent
// sample. Any new sample overwrites the prior queued one — that is the
// latest-value cache.
const BUFFER_SIZE: usize = 1;

fn main() {
    shared::section("ex06 publisher (latest-value cache)");

    // Subscriber goes first; give it time to attach.
    thread::sleep(Duration::from_millis(800));

    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex06 publisher: create node");
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        // history_size(0): no replay — the subscriber's first observation
        // is whatever the publisher most recently wrote into the slot.
        .history_size(0)
        .subscriber_max_buffer_size(BUFFER_SIZE)
        // safe_overflow=true on a 1-slot buffer gives "newest wins":
        // the queued slot is always either empty or holding the most
        // recent sample, and the publisher never blocks.
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex06 publisher: open service");
    let publisher = service
        .publisher_builder()
        .create()
        .expect("ex06 publisher: create publisher");

    let started = Instant::now();
    let mut seq: u64 = 0;

    while started.elapsed() < TOTAL_DURATION {
        seq += 1;
        let sample = publisher
            .loan_uninit()
            .expect("ex06 publisher: loan_uninit");
        // 40-byte POD payload — `write_payload` is the right shortcut.
        // `x = seq as f64` makes the freshness visible at a glance: the
        // subscriber can compare consecutive `x` values to see how many
        // ticks of the publisher it skipped between polls.
        let sample = sample.write_payload(SensorReading {
            seq,
            nanos: 0,
            x: seq as f64,
            y: 0.0,
            z: 0.0,
        });
        sample.send().expect("ex06 publisher: send");

        if node.wait(PUBLISH_CYCLE).is_err() {
            break;
        }
    }

    println!("\nex06 publisher: published {seq} samples (nominal 300).");
}
