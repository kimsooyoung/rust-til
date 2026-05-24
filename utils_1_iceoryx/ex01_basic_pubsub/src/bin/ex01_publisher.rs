//! Part of `ex01_basic_pubsub` — the most minimal iceoryx2 round-trip in the
//! workspace. This binary is the publisher side.
//!
//! It opens an iceoryx2 pub/sub service, creates one publisher, and sends 10
//! `SensorReading` samples at 10 Hz (one every 100 ms). After the tenth send
//! the loop exits and the process terminates.
//!
//! Pairs with `ex01_subscriber` over the service name
//! `utils_1_iceoryx/ex01_basic`. The dispatcher (`just run_ex01`) starts the
//! subscriber first; this binary sleeps briefly on startup so the subscriber
//! has time to attach before the first `send()`.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex01_basic_pubsub --bin ex01_subscriber   # in pane 1
//! cargo run -p ex01_basic_pubsub --bin ex01_publisher    # in pane 2
//! ```

use core::time::Duration;
use std::thread;

use iceoryx2::prelude::*;
use shared::SensorReading;

// The service name is just a string — but publisher AND subscriber must use the
// exact same value, otherwise they would open different SHM segments and never
// see each other.
const SERVICE: &str = "utils_1_iceoryx/ex01_basic";
// 100 ms tick = 10 Hz. `node.wait(CYCLE)` below drives the loop.
const CYCLE: Duration = Duration::from_millis(100);
const ITERATIONS: u64 = 10;

fn main() {
    shared::section("ex01 publisher");

    // Subscribers are launched first by the dispatcher; give them a moment
    // to attach before we start firing samples. If we sent immediately, the
    // first few `send()`s could land before the subscriber's `receive()` loop
    // is running and — depending on `history_size` — be missed.
    thread::sleep(Duration::from_millis(800));

    // `NodeBuilder::new().create::<ipc::Service>()` is the entry point for every
    // iceoryx2 app. A Node owns all communication entities (services, ports,
    // event listeners) for this process and provides `node.wait(Duration)` as
    // the cycle tick. `ipc::Service` selects the cross-process backend — i.e.
    // POSIX shared memory — instead of `local::Service`, which would only
    // route messages inside this process.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex01 publisher: create node");
    // `service_builder(name).publish_subscribe::<T>()` selects the pub/sub
    // messaging pattern and binds it to the payload type. Pub and sub MUST
    // agree on (a) the service name and (b) the payload type — iceoryx2
    // uses both to compute the underlying SHM segment identity.
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        // History size = how many past samples a fresh subscriber sees on
        // attach. Setting 8 means even a subscriber that joins slightly late
        // can still catch up on the last 8 published values.
        .history_size(8)
        // Per-subscriber in-flight queue size. Once it is full, behaviour
        // depends on `enable_safe_overflow` below.
        .subscriber_max_buffer_size(8)
        // `true` here = newest samples overwrite oldest when the queue fills,
        // i.e. the buffer is silently lossy from the subscriber's perspective.
        // For a 10-sample demo at 10 Hz this is irrelevant — ex04 is where
        // the consequence becomes visible.
        .enable_safe_overflow(true)
        // Idempotent: opens the service if it already exists, creates it
        // otherwise. Both sides call this so neither cares about start order.
        .open_or_create()
        .expect("ex01 publisher: open service");
    // A publisher port is the actual handle used to loan SHM slots and send.
    // A service can have multiple publishers (subject to `max_publishers`);
    // this example only needs one.
    let publisher = service
        .publisher_builder()
        .create()
        .expect("ex01 publisher: create publisher");

    for seq in 1..=ITERATIONS {
        let x = seq as f64;
        let y = seq as f64 * 0.5;
        let z = seq as f64 * 0.2;

        // `loan_uninit()` reserves a slot inside the SHM-backed publisher
        // ring buffer and returns a `SampleMutUninit` wrapping a
        // `MaybeUninit<SensorReading>`. The bytes are uninitialised — we
        // must write them before calling `assume_init` / `write_payload`.
        let sample = publisher
            .loan_uninit()
            .expect("ex01 publisher: loan_uninit");
        // `write_payload(value)` is the convenience shortcut for small POD
        // payloads: it moves `value` into the loaned slot and returns a
        // fully-initialised `SampleMut`, no `unsafe` required. For a
        // 40-byte `SensorReading` the compiler can elide the stack temp,
        // and even if it cannot, copying 40 bytes is irrelevant.
        // Compare with ex03's `BigFrame`, where the same shortcut would
        // materialise 1 MiB on the stack and defeat the zero-copy lesson.
        let sample = sample.write_payload(SensorReading {
            seq,
            nanos: 0,
            x,
            y,
            z,
        });
        // `send()` makes the slot visible to all subscribers and returns
        // ownership of the slot back to iceoryx2.
        sample.send().expect("ex01 publisher: send");

        println!("pub  seq={seq:>2}  x={x:>5.1}  y={y:>5.1}  z={z:>5.1}");

        // `node.wait(cycle)` sleeps for `cycle` while also servicing any
        // internal iceoryx2 bookkeeping. Use this instead of plain
        // `thread::sleep` whenever a Node is around.
        if node.wait(CYCLE).is_err() {
            break;
        }
    }

    println!("\nex01 publisher: done.");
}
