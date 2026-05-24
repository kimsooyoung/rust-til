//! Part of `ex02_multi_sub_frequencies` — multiple subscribers polling the same
//! service at different rates. This binary is the publisher side.
//!
//! It fires a `SensorReading` once per millisecond (1 kHz) for 10 seconds —
//! roughly 10000 samples. Each payload's `nanos` field is stamped immediately
//! before `send()` with `shared::epoch_ns()` — wall-clock nanoseconds since
//! `UNIX_EPOCH`. The subscriber reads the same wall clock at receive time and
//! subtracts to recover end-to-end latency.
//!
//! Why not `Instant::now()` for the stamp? `Instant` is an opaque per-process
//! anchor: each process picks its own zero at program start, so a publisher's
//! `Instant` and a subscriber's `Instant` are not comparable — subtracting
//! them would add a constant cross-process startup offset (often hundreds of
//! ms under a tmux dispatcher) to every measurement. `SystemTime` /
//! `CLOCK_REALTIME` is shared host-wide, so the offset term disappears.
//!
//! Pairs with `ex02_subscriber` (run multiple instances, each with its own
//! cycle/label) over the service name `utils_1_iceoryx/ex02_multi_sub`.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex02_multi_sub_frequencies --bin ex02_subscriber -- 1   fast
//! cargo run -p ex02_multi_sub_frequencies --bin ex02_subscriber -- 10  med
//! cargo run -p ex02_multi_sub_frequencies --bin ex02_subscriber -- 100 slow
//! cargo run -p ex02_multi_sub_frequencies --bin ex02_publisher
//! ```

use core::time::Duration;
use std::thread;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::SensorReading;

const SERVICE: &str = "utils_1_iceoryx/ex02_multi_sub";
// 1 ms tick = 1 kHz nominal publish rate.
const PUBLISH_CYCLE: Duration = Duration::from_millis(1);
const TOTAL_DURATION: Duration = Duration::from_millis(10000);
// Per-subscriber queue size. 256 is comfortably larger than 1 kHz * the
// slowest subscriber's cycle (100 ms = 100 unread samples), so no subscriber
// should overflow due to draining cadence alone — overflow here would mean
// the subscriber is genuinely too slow to keep up.
const BUFFER_SIZE: usize = 256;
// Service is configured to support up to 8 concurrent subscribers — we
// typically only run 3 (fast/med/slow), but the headroom is free.
const MAX_SUBSCRIBERS: usize = 8;

fn main() {
    shared::section("ex02 publisher");

    // Subscribers are launched first by the dispatcher; give them time to attach.
    thread::sleep(Duration::from_millis(800));

    // Standard iceoryx2 entry point: a Node owns all per-process resources.
    // `ipc::Service` enables cross-process communication via shared memory;
    // `local::Service` would not see subscribers in other processes.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex02 publisher: create node");
    // Publisher and every subscriber must agree on this exact service config.
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        // history_size(0): late joiners do NOT replay older samples. We want
        // each subscriber's measurement window to start when *it* started,
        // not bleed in samples from before it attached.
        .history_size(0)
        // 256-slot per-subscriber queue, enough headroom that overflow signals
        // a genuinely-slow consumer, not a normal drain cadence.
        .subscriber_max_buffer_size(BUFFER_SIZE)
        // Cap the number of subscriber ports the service will admit.
        // iceoryx2 reserves shared-memory resources up front based on this,
        // so we set it explicitly to make capacity intentional.
        .max_subscribers(MAX_SUBSCRIBERS)
        // safe_overflow=true: if a subscriber falls behind, its oldest queued
        // samples are silently dropped to make room. This decouples the
        // publisher from the slowest consumer — exactly what a streaming
        // sensor wants.
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex02 publisher: open service");
    let publisher = service
        .publisher_builder()
        .create()
        .expect("ex02 publisher: create publisher");

    // `started` is a process-local pacing anchor for the publish-loop
    // termination check (`started.elapsed() < TOTAL_DURATION`). It never
    // crosses the process boundary, so `Instant` is the correct choice here.
    let started = Instant::now();
    let mut seq: u64 = 0;

    while started.elapsed() < TOTAL_DURATION {
        seq += 1;
        // Reserve an SHM slot. For a 40-byte payload the slot is tiny; we
        // could equally call `publisher.send_copy(...)` but stick with the
        // loan/init/send shape for consistency with ex03.
        let sample = publisher
            .loan_uninit()
            .expect("ex02 publisher: loan_uninit");
        // Capture `nanos` AS LATE AS POSSIBLE — right before send — so the
        // measured latency reflects publish-to-receive, not publish-to-loan.
        // Anything that happens before this line is excluded from the metric.
        // `epoch_ns()` returns wall-clock ns since `UNIX_EPOCH`, comparable to
        // the subscriber's own `shared::epoch_ns()` read on receive.
        let now_ns = shared::epoch_ns();
        // `write_payload` moves a fully-formed `SensorReading` into the slot
        // and yields an initialised `SampleMut`. Safe and ergonomic for
        // small POD payloads.
        let sample = sample.write_payload(SensorReading {
            seq,
            nanos: now_ns,
            x: seq as f64,
            y: 0.0,
            z: 0.0,
        });
        sample.send().expect("ex02 publisher: send");

        // `node.wait(cycle)` is the standard iceoryx2 cycle tick — sleep plus
        // a chance for the runtime to service its bookkeeping. It can return
        // `Err` to signal shutdown.
        if node.wait(PUBLISH_CYCLE).is_err() {
            break;
        }
    }

    let elapsed = started.elapsed();
    println!(
        "\nex02 publisher: published {seq} samples in {:.2}s (nominal {:.0} Hz).",
        elapsed.as_secs_f64(),
        seq as f64 / elapsed.as_secs_f64().max(1e-9)
    );
}
